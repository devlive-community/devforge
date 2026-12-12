use devforge_base::{Error, PluginId};
use serde_json::json;

use super::{FORMAT, Formatters};
use crate::documents::Documents;
use crate::structure::ProviderDef;

fn def(extensions: &[&str]) -> ProviderDef {
    ProviderDef {
        plugin: PluginId::parse("com.example.sample").expect("id"),
        language: String::new(),
        implementation: "format".into(),
        extensions: extensions.iter().map(|e| e.to_string()).collect(),
        filenames: Vec::new(),
    }
}

/// An open document of `text` in a file named `name`.
fn open(name: &str, text: &str) -> (tempfile::TempDir, Documents, devforge_core::DocumentId) {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join(name);
    std::fs::write(&file, text).expect("write");
    let documents = Documents::new().expect("documents");
    let id = documents.open("project-1", &file).expect("open").id;
    (dir, documents, id)
}

#[test]
fn the_formatted_text_replaces_the_document_as_one_change() {
    let (_dir, documents, id) = open("a.sample", "a{\n  b;\n}");
    let formatters = Formatters::default();
    formatters.add(def(&[".sample"]));
    formatters.set_caller(|plugin, implementation, method, args| {
        assert_eq!(
            (plugin.as_str(), implementation, method),
            ("com.example.sample", "format", FORMAT)
        );
        assert!(args["text"].is_string() && args["path"].is_string());
        Ok(json!({"text": "a {\n    b;\n}\n"}))
    });
    let formatted = formatters.format(&documents, id).expect("formats");
    assert!(formatted.changed);
    assert_eq!(documents.get(id).expect("doc").text, "a {\n    b;\n}\n");
    assert!(documents.get(id).expect("doc").dirty);

    // Formatting what is formatted changes nothing; undo takes the whole change back.
    let again = formatters.format(&documents, id).expect("formats");
    assert!(!again.changed);
    documents.undo(id).expect("undo");
    assert_eq!(documents.get(id).expect("doc").text, "a{\n  b;\n}");
}

#[test]
fn a_formatter_may_decline_and_files_without_one_are_left_alone() {
    let (_dir, documents, id) = open("a.sample", "broken {");
    let formatters = Formatters::default();
    formatters.set_caller(|_, _, _, _| Ok(json!({"reason": "sample.syntax-errors"})));
    let none = formatters.format(&documents, id).expect("no formatter");
    assert_eq!(
        (none.changed, none.plugin, none.reason),
        (false, None, None)
    );

    formatters.add(def(&[".sample"]));
    let declined = formatters.format(&documents, id).expect("declines");
    assert!(!declined.changed);
    assert_eq!(declined.reason.as_deref(), Some("sample.syntax-errors"));
    assert_eq!(documents.get(id).expect("doc").text, "broken {");
}

#[test]
fn a_failing_formatter_passes_its_error_on() {
    let (_dir, documents, id) = open("a.sample", "x");
    let formatters = Formatters::default();
    formatters.add(def(&[".sample"]));
    formatters.set_caller(|_, _, _, _| Err(Error::new("plugin.not-running")));
    let error = formatters.format(&documents, id).expect_err("fails");
    assert_eq!(error.code(), "plugin.not-running");
}
