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
    assert_eq!(names, ["git_status", "git_diff", "git_log"]);
}
