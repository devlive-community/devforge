use std::path::PathBuf;

use super::{RULE, check};
use crate::rules::SourceFile;

fn file(path: &str, text: &str) -> SourceFile {
    SourceFile {
        path: PathBuf::from(path),
        text: text.into(),
    }
}

const MANIFEST: &str = r#"schema = 1
[plugin]
id = "org.example.maven"
name = "maven.name"

[[actions]]
id = "maven.reload"
text = "action.reload"

[[extension-points]]
name = "provider"

[[extensions."org.devlive.devforge.platform.toolWindow"]]
id = "projects"
title = "toolwindow.title"
"#;

#[test]
fn every_text_key_needs_its_english_text() {
    let files = [
        file("plugins/maven/plugin.toml", MANIFEST),
        file(
            "plugins/maven/locales/en.json",
            r#"{"maven.name": "Maven", "action.reload": "Reload"}"#,
        ),
    ];
    let violations = check(&files);
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert_eq!(violations[0].rule, RULE);
    assert_eq!(violations[0].line, 15);
    assert!(violations[0].message.contains("toolwindow.title"));
}

#[test]
fn a_plugin_without_english_texts_shows_every_key() {
    let violations = check(&[file("plugins/maven/plugin.toml", MANIFEST)]);
    let mut keys: Vec<&str> = violations
        .iter()
        .map(|v| v.message.split('`').nth(1).unwrap_or_default())
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["action.reload", "maven.name", "toolwindow.title"]);
}

#[test]
fn files_outside_plugins_are_not_manifests() {
    assert!(check(&[file("crates/x/plugin.toml", MANIFEST)]).is_empty());
}

#[test]
fn messages_use_icu_placeholders() {
    let files = [
        file(
            "plugins/maven/locales/zh-CN.json",
            "{\n  \"a\": \"{name} ok\",\n  \"b\": \"needs {{product}}\"\n}",
        ),
        file("frontend/locales/en.json", "{\"x\": \"{{kept}}\"}"),
    ];
    let violations = check(&files);
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert_eq!(violations[0].line, 3);
}

#[test]
fn patterns_of_run_rules_are_not_texts() {
    let manifest = r#"[[extensions."p.runConfigurationType"]]
title = "run.title"
[extensions."p.runConfigurationType".rules]
lines = [{ pattern = "^main", name = "main" }]
"#;
    let violations = check(&[file("plugins/toy/plugin.toml", manifest)]);
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].message.contains("run.title"));
}
