use std::path::Path;

use devforge_ai::{Ignore, Risk};
use devforge_base::{CancellationToken, Error};
use devforge_plugin_manifest::Manifest;
use serde_json::{Value, json};

use super::{PluginTools, tool_def};
use crate::ai_tools::ToolCx;

fn manifest() -> Manifest {
    Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.git"
name = "plugin.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest")
}

fn payload(name: &str) -> Value {
    json!({
        "id": "status",
        "tool": name,
        "instructions": "The changed files.",
        "risk": "read",
        "impl": "ai",
        "schema": { "type": "object", "properties": { "path": { "type": "string" } } }
    })
}

#[test]
fn tools_are_checked_when_declared() {
    let def = tool_def(&manifest(), &payload("git_status")).expect("tool");
    assert_eq!(def.spec.def.name, "git_status");
    assert_eq!(def.spec.risk, Risk::Read);
    assert_eq!(def.implementation, "ai");
    let reason = |payload: Value| {
        tool_def(&manifest(), &payload)
            .expect_err("invalid")
            .param("reason")
            .map(|p| format!("{p:?}"))
            .unwrap_or_default()
    };
    assert!(reason(payload("Git-Status")).contains("lowercase"));
    let mut array = payload("ok");
    array["schema"] = json!({ "type": "array" });
    assert!(reason(array).contains("object"));
    let mut quiet = payload("ok");
    quiet["instructions"] = json!("  ");
    assert!(reason(quiet).contains("instructions"));
    let mut risky = payload("ok");
    risky["risk"] = json!("explode");
    assert!(!reason(risky).is_empty());
}

#[test]
fn tools_run_in_the_plugin_and_keep_ignored_files_home() {
    let tools = PluginTools::default();
    tools.add(tool_def(&manifest(), &payload("git_status")).expect("tool"));
    // A second tool of the same name is left out.
    let mut other = payload("git_status");
    other["instructions"] = json!("Another.");
    tools.add(tool_def(&manifest(), &other).expect("tool"));
    tools.set_caller(|plugin, implementation, method, args, _timeout| {
        assert_eq!(
            (plugin.as_str(), implementation, method),
            ("com.example.git", "ai", "run")
        );
        match args["input"]["path"].as_str() {
            Some("secret") => Ok(json!({ "text": "KEY=1", "files": [".env"] })),
            Some("bad") => Ok(json!({ "answer": 1 })),
            Some("fail") => Err(Error::new("git.failed")),
            _ => Ok(json!({
                "text": format!("{} in {}", args["tool"].as_str().unwrap_or_default(), args["workspace"].as_str().unwrap_or_default()),
                "files": ["/w/src/a.rs"]
            })),
        }
    });
    let found = tools.tools();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].spec().def.description, "The changed files.");
    let ignore = Ignore::new([".env"]);
    let token = CancellationToken::new();
    let open = |_: &Path| None;
    let cx = ToolCx {
        root: Path::new("/w"),
        ignore: &ignore,
        token: &token,
        open_text: &open,
        tell: &|_| {},
        sandbox: devforge_ai::Confinement::default(),
    };
    let answer = found[0].run(&cx, &json!({})).expect("run");
    assert_eq!(answer.text, "git_status in /w");
    assert_eq!(answer.files, ["src/a.rs"]);
    let code = |path: &str| {
        found[0]
            .run(&cx, &json!({ "path": path }))
            .expect_err(path)
            .code()
            .to_string()
    };
    assert_eq!(code("secret"), "ai.policy-blocked");
    assert_eq!(code("bad"), "ai.tool-answer-invalid");
    assert_eq!(code("fail"), "git.failed");
    tools.remove_plugin(&manifest().id().clone());
    assert!(tools.tools().is_empty());
}

#[test]
fn the_git_plugin_declares_its_agent_tools() {
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/git/plugin.toml"),
    )
    .expect("git manifest");
    let manifest = Manifest::parse(&text).expect("manifest");
    let names: Vec<String> = manifest
        .extensions
        .get(super::AI_TOOL_POINT)
        .into_iter()
        .flatten()
        .map(|payload| tool_def(&manifest, payload).expect("tool").spec.def.name)
        .collect();
    assert_eq!(names[..3], ["git_status", "git_diff", "git_log"]);
    assert_eq!(names[3..], ["git_new_branch", "git_commit", "git_push"]);
}

#[test]
fn a_long_call_is_asked_again_and_its_changes_are_written_or_refused() {
    use std::sync::{Arc, Mutex};

    let project = tempfile::tempdir().expect("project");
    let root = project.path();
    std::fs::write(root.join("a.txt"), "one\ntwo\n").expect("a");
    let mut long = payload("work");
    long["risk"] = json!("execute");
    let tools = PluginTools::default();
    tools.add(tool_def(&manifest(), &long).expect("tool"));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&calls);
    tools.set_caller(move |_, _, method, args, _| {
        seen.lock()
            .expect("calls")
            .push((method.to_string(), args.clone()));
        Ok(match method {
            "run" => json!({ "pending": 7, "progress": [{ "title": "A", "state": "running" }] }),
            "poll" => json!({
                "text": "Worked.",
                "progress": [{ "title": "A", "state": "done" }],
                "keep": [1],
                "changes": [
                    { "path": "a.txt", "before": "one\ntwo\n", "after": "one\n2\n" },
                    { "path": "b.txt", "after": "new\n" }
                ]
            }),
            _ => Value::Null,
        })
    });
    let applied = Arc::new(Mutex::new(Vec::new()));
    let sets = Arc::clone(&applied);
    tools.set_ide(&Arc::new(crate::ai_ide_tools::Ide {
        symbols: Box::new(|_, _, _| Vec::new()),
        problems: Box::new(|_| None),
        open_files: Box::new(Vec::new),
        apply: Box::new(move |set| {
            sets.lock().expect("sets").push(set);
            Ok(devforge_refactor::Undo::default())
        }),
    }));
    let told = Mutex::new(Vec::new());
    let token = CancellationToken::new();
    let run = || {
        tools.tools()[0].run(
            &ToolCx {
                root,
                ignore: &Ignore::default(),
                token: &token,
                open_text: &|_: &Path| None,
                tell: &|parts| told.lock().expect("told").push(parts.to_vec()),
                sandbox: devforge_ai::Confinement::default(),
            },
            &json!({}),
        )
    };
    let answer = run().expect("worked");
    assert_eq!(answer.text, "Worked.");
    assert!(answer.undo.is_some());
    let states: Vec<_> = told
        .lock()
        .expect("told")
        .iter()
        .map(|parts: &Vec<crate::ai_tools::Progress>| parts[0].state)
        .collect();
    assert_eq!(
        states,
        [
            crate::ai_tools::ProgressState::Running,
            crate::ai_tools::ProgressState::Done
        ]
    );
    {
        let sets = applied.lock().expect("sets");
        assert_eq!(sets[0].changes.len(), 2);
        let devforge_refactor::Operation::Edit { edits } = &sets[0].changes[0].operation else {
            panic!("an edit");
        };
        assert_eq!(
            (edits[0].start, edits[0].end, edits[0].text.as_str()),
            (4, 7, "2")
        );
    }
    let last = |calls: &Mutex<Vec<(String, Value)>>| {
        calls.lock().expect("calls").last().cloned().expect("call")
    };
    let (method, args) = last(&calls);
    assert_eq!(method, "applied");
    assert_eq!((&args["keep"], &args["refused"]), (&json!([1]), &json!([])));

    // The user changed a file meanwhile: nothing is written.
    std::fs::write(root.join("a.txt"), "mine\n").expect("a");
    let answer = run().expect("refused");
    assert!(answer.undo.is_none());
    assert!(answer.text.contains("a.txt changed meanwhile"));
    assert_eq!(applied.lock().expect("sets").len(), 1);
    assert_eq!(last(&calls).1["refused"], json!(["a.txt"]));

    token.cancel();
    assert_eq!(
        run().expect_err("stopped").code(),
        Error::cancelled().code()
    );
    assert_eq!(last(&calls).0, "cancel");
}
