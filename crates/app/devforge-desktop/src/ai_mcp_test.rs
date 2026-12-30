use std::path::Path;

use serde_json::json;

use devforge_ai::agent::{Risk, ToolSpec};
use devforge_ai::model::ToolDef;

use super::{Origin, fill_in, on_demand, parse_project, parse_servers, tool_name};

#[test]
fn variables_are_filled_in_and_unknown_ones_left() {
    let env = |name: &str| (name == "TOKEN").then(|| "t0k".to_string());
    let root = Path::new("/work/app");
    assert_eq!(
        fill_in("Bearer ${env:TOKEN} at ${workspaceFolder}/x", root, &env),
        "Bearer t0k at /work/app/x"
    );
    assert_eq!(
        fill_in("${env:NONE} ${other} ${open", root, &env),
        "${env:NONE} ${other} ${open"
    );
}

#[test]
fn servers_need_a_command_or_a_url_and_a_plain_name() {
    let servers = parse_servers(
        &json!({
            "files": { "command": "npx", "args": ["-y", "server-files"] },
            "docs": { "url": "https://mcp.example.com/mcp", "headers": { "Authorization": "x" } },
            "both": { "command": "a", "url": "b" },
            "bad name": { "command": "a" },
            "typed": { "type": "stdio", "command": "a", "disabled": true }
        }),
        Origin::Settings,
    );
    let names: Vec<String> = servers
        .iter()
        .map(|s| match s {
            Ok(s) => s.name.clone(),
            Err(e) => e.code().to_string(),
        })
        .collect();
    assert_eq!(
        names.iter().filter(|n| *n == "mcp.config-invalid").count(),
        2
    );
    for name in ["files", "docs", "typed"] {
        assert!(names.contains(&name.to_string()), "{name}");
    }
    let typed = servers
        .into_iter()
        .flatten()
        .find(|s| s.name == "typed")
        .expect("typed");
    assert!(typed.config.disabled);
}

#[test]
fn a_project_file_names_its_servers_either_way() {
    let one = parse_project(r#"{"servers": {"a": {"command": "x"}}}"#);
    let other = parse_project(r#"{"mcpServers": {"b": {"url": "http://localhost:1/mcp"}}}"#);
    assert_eq!(one.len(), 1);
    assert_eq!(other[0].as_ref().expect("b").origin, Origin::Project);
    assert_eq!(
        parse_project("{").remove(0).expect_err("bad").code(),
        "mcp.config-invalid"
    );
}

#[test]
fn tool_names_keep_to_the_letters_models_accept() {
    assert_eq!(tool_name("files", "read.file"), "mcp__files__read_file");
    assert_eq!(tool_name("s", &"x".repeat(80)).len(), 64);
}

#[test]
fn only_many_tools_are_told_by_name_unless_the_user_says_so() {
    let tools: Vec<ToolSpec> = (0..40)
        .map(|n| ToolSpec {
            def: ToolDef {
                name: format!("mcp__shop__tool_{n}"),
                description: "What it does, at some length. ".repeat(20),
                input_schema: json!({ "type": "object" }),
            },
            risk: Risk::Execute,
        })
        .collect();
    let all: Vec<&ToolSpec> = tools.iter().collect();
    let few = &all[..3];
    assert_eq!(on_demand(None, &all).len(), 40);
    assert!(on_demand(Some("auto"), few).is_empty());
    assert_eq!(on_demand(Some("always"), few).len(), 3);
    assert!(on_demand(Some("never"), &all).is_empty());
    assert!(on_demand(Some("always"), &[]).is_empty());
}
