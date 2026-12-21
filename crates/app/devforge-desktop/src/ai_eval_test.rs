use std::path::Path;

use serde_json::json;

use super::{Expect, Recording, Turn, cases, check, run_case};

/// Every case under `evals/` passes; `cargo xtask ai-eval` runs this with a report file and,
/// to run one case, its name.
#[test]
fn every_case_passes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("evals");
    let only = std::env::var("DEVFORGE_AI_EVAL_CASE").ok();
    let outcomes: Vec<_> = cases(&root)
        .into_iter()
        .filter(|dir| only.as_deref().is_none_or(|name| dir.ends_with(name)))
        .map(|dir| run_case(&dir).expect("case"))
        .collect();
    assert!(!outcomes.is_empty(), "no case");
    if let Ok(report) = std::env::var("DEVFORGE_AI_EVAL_REPORT") {
        std::fs::write(
            report,
            serde_json::to_string_pretty(&outcomes).expect("json"),
        )
        .expect("report");
    }
    let failed: Vec<_> = outcomes.iter().filter(|o| !o.passed).collect();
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
    let outcome = run_case(&case).expect("run");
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
