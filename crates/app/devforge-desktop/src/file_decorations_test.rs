use std::sync::Arc;

use devforge_base::PluginId;
use serde_json::json;

use super::FileDecorations;

/// An absolute path on every system.
fn at(path: &str) -> String {
    std::env::temp_dir().join(path).display().to_string()
}

fn git() -> PluginId {
    PluginId::parse("org.devlive.devforge.git").expect("id")
}

#[test]
fn a_plugin_s_marks_replace_its_earlier_ones_and_stay_inside_the_project() {
    let decorations = FileDecorations::new(Arc::default());
    decorations
        .set(
            &git(),
            json!({ "project": at("w"), "entries": [
                { "path": at("w/src/A.java"), "kind": "modified" },
                { "path": at("w/target"), "kind": "ignored", "folder": true },
                { "path": at("elsewhere/B.java"), "kind": "added" },
                { "path": at("w/../etc/passwd"), "kind": "added" },
                { "path": "relative/C.java", "kind": "added" },
            ] }),
        )
        .expect("set");
    let marks = decorations.of(std::path::Path::new(&at("w")));
    assert_eq!(marks.len(), 1);
    assert_eq!(
        marks[0]["entries"],
        json!([
            { "path": at("w/src/A.java"), "kind": "modified" },
            { "path": at("w/target"), "kind": "ignored", "folder": true },
        ])
    );
    assert!(
        decorations
            .of(std::path::Path::new(&at("other")))
            .is_empty()
    );

    decorations
        .set(&git(), json!({ "project": at("w"), "entries": [] }))
        .expect("cleared");
    assert!(decorations.of(std::path::Path::new(&at("w"))).is_empty());
}

#[test]
fn unknown_kinds_and_stopped_plugins_are_handled() {
    let decorations = FileDecorations::new(Arc::default());
    assert_eq!(
        decorations
            .set(
                &git(),
                json!({ "project": at("w"), "entries": [{ "path": at("w/a"), "kind": "shiny" }] })
            )
            .expect_err("unknown kind")
            .code(),
        "decorations.invalid"
    );
    decorations
        .set(
            &git(),
            json!({ "project": at("w"), "entries": [{ "path": at("w/a"), "kind": "conflict" }] }),
        )
        .expect("set");
    decorations.remove_plugin(&git());
    assert!(decorations.of(std::path::Path::new(&at("w"))).is_empty());
}
