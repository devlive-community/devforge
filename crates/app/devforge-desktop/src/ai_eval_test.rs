use std::path::{Path, PathBuf};

use serde_json::json;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use devforge_ai::{Ai, ProviderDef, Route};
use devforge_base::PluginId;

use super::{Expect, Outcome, Recording, Replay, Turn, cases, check, run_case, run_live};

/// Every case under `evals/` passes; `cargo xtask ai-eval` runs this with a report file and,
/// to run one case, its name.
#[test]
fn every_case_passes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("evals");
    let only = std::env::var("DEVFORGE_AI_EVAL_CASE").ok();
    let outcomes: Vec<_> = cases(&root)
        .into_iter()
        .filter(|dir| only.as_deref().is_none_or(|name| dir.ends_with(name)))
        .map(|dir| {
            let work = tempfile::tempdir().expect("work");
            run_case(&dir, work.path()).expect("case")
        })
        .collect();
    assert!(!outcomes.is_empty(), "no case");
    if let Ok(report) = std::env::var("DEVFORGE_AI_EVAL_REPORT") {
        std::fs::write(
            report,
            serde_json::to_string_pretty(&outcomes).expect("json"),
        )
        .expect("report");
    }
    let failed: Vec<_> = outcomes
        .iter()
        .filter(|o| !o.passed && !o.skipped)
        .collect();
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn a_recording_that_no_longer_fits_fails_the_case() {
    let dir = tempfile::tempdir().expect("dir");
    let case = dir.path().join("off");
    std::fs::create_dir_all(case.join("project")).expect("project");
    std::fs::write(case.join("project/a.txt"), "alpha\n").expect("a");
    std::fs::write(case.join("case.toml"), "task = \"Read a.txt\"\n").expect("case");
    let recording = Recording {
        turns: vec![
            Turn {
                calls: vec![super::Call {
                    name: "read_file".into(),
                    input: json!({ "path": "a.txt" }),
                }],
                ..Turn::default()
            },
            Turn {
                sees: Some("beta".into()),
                text: "It says beta.".into(),
                ..Turn::default()
            },
        ],
    };
    std::fs::write(
        case.join("replay.json"),
        serde_json::to_string(&recording).expect("json"),
    )
    .expect("replay");
    let work = tempfile::tempdir().expect("work");
    let outcome = run_case(&case, work.path()).expect("run");
    assert!(!outcome.passed);
    assert!(
        outcome.failures[0].contains("beta"),
        "{:?}",
        outcome.failures
    );
}

#[test]
fn files_are_checked_against_what_is_expected() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(dir.path().join("a.txt"), "one two\n").expect("a");
    let expect = |file: &str| Expect {
        file: file.into(),
        contains: vec!["one".into()],
        lacks: vec!["two".into()],
        equals: None,
        absent: false,
    };
    assert_eq!(
        check(dir.path(), &[expect("a.txt")]),
        ["a.txt still holds \"two\""]
    );
    assert_eq!(check(dir.path(), &[expect("b.txt")]), ["b.txt is missing"]);
}

/// Runs `case` as with a real model, which is a recording here too; what it came to and what is
/// left of `budget`.
fn live(case: &Path, recorded: Recording, budget: u64) -> ((Outcome, Recording), u64) {
    let ai = Arc::new(Ai::new(Arc::new(Replay::new(recorded))));
    ai.add(ProviderDef {
        id: "org.example.models.one".into(),
        plugin: PluginId::parse("org.example.models").expect("id"),
        title: "one".into(),
        implementation: "provider".into(),
        models: vec![],
        dynamic_models: false,
        hosts: vec![],
    });
    let route = Route {
        provider: "org.example.models.one".into(),
        model: "m".into(),
        effort: None,
    };
    let work = tempfile::tempdir().expect("work");
    let left = Arc::new(AtomicU64::new(budget));
    let ran = run_live(case, work.path(), &ai, &route, &left).expect("run");
    (ran, left.load(Ordering::SeqCst))
}

fn case(name: &str) -> (PathBuf, Recording) {
    let case = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("evals")
        .join(name);
    let text = std::fs::read_to_string(case.join("replay.json")).expect("replay");
    let recorded = serde_json::from_str(&text).expect("json");
    (case, recorded)
}

/// Confined, builds and tests work as they do otherwise.
#[test]
fn a_live_run_builds_and_tests_confined() {
    for name in ["fix-failing-test", "rust-build-error"] {
        let (case, recorded) = case(name);
        let ((outcome, _), _) = live(&case, recorded, 1_000_000);
        assert!(outcome.passed || outcome.skipped, "{outcome:?}");
        assert!(!cfg!(target_os = "macos") || outcome.passed, "{outcome:?}");
    }
}

/// An agent that does nothing passes no case that tries the project out.
#[test]
fn the_projects_do_not_work_from_the_start() {
    for dir in cases(&Path::new(env!("CARGO_MANIFEST_DIR")).join("evals")) {
        if !dir.join("hidden").is_dir() {
            continue;
        }
        let idle = Recording {
            turns: vec![Turn {
                text: "Done.".into(),
                ..Turn::default()
            }],
        };
        let ((outcome, _), _) = live(&dir, idle, 1_000_000);
        assert!(!outcome.passed, "{outcome:?}");
        assert!(outcome.skipped || !outcome.failures.is_empty());
    }
}

#[test]
fn a_live_run_is_recorded_and_ends_with_its_budget() {
    let (case, recorded) = case("fix-bug");
    let run = |budget: u64| live(&case, recorded.clone(), budget);
    let ((outcome, recording), left) = run(1_000_000);
    assert!(outcome.passed, "{:?}", outcome.failures);
    assert_eq!(recording.turns.len(), recorded.turns.len());
    assert_eq!(recording.turns[1].calls[0].name, "edit_file");
    assert_eq!(
        left,
        1_000_000 - outcome.input_tokens - outcome.output_tokens
    );
    let ((outcome, recording), left) = run(1);
    assert!(!outcome.passed);
    assert_eq!((recording.turns.len(), left), (1, 0));
    assert!(outcome.failures[0].contains("eval.budget-spent"));
}

#[test]
fn only_listed_commands_run_and_the_project_is_tried_out() {
    let dir = tempfile::tempdir().expect("dir");
    let case = dir.path().join("runs");
    let write = |file: &str, text: &str| {
        let path = case.join(file);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
        std::fs::write(path, text).expect("write");
    };
    write("project/a.txt", "alpha\n");
    write("hidden/b.txt", "beta\n");
    let call = |sees: &str, command: &str| json!({ "sees": sees, "calls": [{ "name": "terminal_command", "input": { "command": command } }] });
    let turns = json!({ "turns": [
        call("", "echo other"),
        call("eval.command-not-listed", "echo hello"),
        { "sees": "hello", "text": "Done." },
    ] });
    write("replay.json", &turns.to_string());
    let outcome = |more: &str| {
        write(
            "case.toml",
            &format!("task = \"t\"\ncommands = [\"echo hello\"]\n{more}"),
        );
        let work = tempfile::tempdir().expect("work");
        run_case(&case, work.path()).expect("run")
    };
    let hidden = "[[run]]\nwith = \"hidden\"\ncommand = \"git --version && cd hidden\"\n";
    let failed = outcome(hidden);
    assert!(!failed.passed);
    assert!(
        failed.failures[0].contains("with hidden should work"),
        "{failed:?}"
    );
    assert!(outcome(&format!("{hidden}fails = true\n")).passed);
    let skipped = outcome("needs = [\"no-such-program\"]\n");
    assert!(skipped.skipped && !skipped.passed && skipped.failures.is_empty());
}

#[test]
fn a_tool_the_run_had_to_use_is_missed() {
    let turns = [super::Turn {
        calls: vec![super::Call {
            name: "read_file".into(),
            input: serde_json::Value::Null,
        }],
        ..super::Turn::default()
    }];
    let wanted = ["read_file".to_string(), "investigate".to_string()];
    assert_eq!(
        super::unused(&wanted, &turns),
        ["it never used investigate"]
    );
}

#[test]
fn files_read_for_the_run_and_again_by_it_are_counted() {
    let turn = |sub: bool, path: &str| super::Turn {
        sub,
        calls: vec![super::Call {
            name: "read_file".into(),
            input: json!({ "path": path }),
        }],
        ..super::Turn::default()
    };
    let turns = [
        turn(false, "first.js"),
        turn(true, "first.js"),
        turn(true, "a.js"),
        turn(false, "./a.js"),
        turn(false, "own.js"),
    ];
    assert_eq!(super::reread(&turns), ["a.js"]);
    assert!(super::wasted(Some(1), &turns).is_none());
    assert!(super::wasted(None, &turns).is_none());
    assert!(super::wasted(Some(0), &turns).is_some());
}
