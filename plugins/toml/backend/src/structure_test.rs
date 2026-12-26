use std::sync::Arc;

use devforge_json_schema::{Loader, Remote, Settings};
use serde_json::json;

use super::analyze;
use crate::shown::Structure;

pub(crate) struct Offline;

impl Remote for Offline {
    fn fetch(&self, _: &str) -> Result<String, String> {
        Err("no network".to_string())
    }

    fn changed(&self) {}

    fn spawn(&self, job: Box<dyn FnOnce() + Send>) {
        job();
    }
}

fn structure(text: &str) -> Structure {
    let loader = Arc::new(Loader::new(Arc::new(Offline), None));
    analyze(&loader, &Settings::default(), "/p/a.toml", text)
}

fn styled<'a>(structure: &Structure, text: &'a str, style: &str) -> Vec<&'a str> {
    let found = structure.highlights.iter().find(|h| h.style == style);
    let spans = found.map(|h| h.spans.as_slice()).unwrap_or_default();
    let (pairs, _) = spans.as_chunks::<2>();
    pairs
        .iter()
        .map(|[start, end]| &text[*start..*end])
        .collect()
}

#[test]
fn a_file_is_colored_folded_and_outlined() {
    let text = "# c\n[package]\nname = \"x\"\nn = 1\nok = true\n\n[[bin]]\nname = 'tool'\nlist = [\n  1,\n]\n";
    let shown = structure(text);
    assert_eq!(styled(&shown, text, "type"), ["package", "bin"]);
    assert_eq!(
        styled(&shown, text, "property"),
        ["name", "n", "ok", "name", "list"]
    );
    assert_eq!(styled(&shown, text, "string"), ["\"x\"", "'tool'"]);
    assert_eq!(styled(&shown, text, "constant"), ["true"]);
    let folds: Vec<&str> = shown
        .folds
        .iter()
        .map(|[start, end]| &text[*start..*end])
        .collect();
    assert_eq!(folds.len(), 3);
    assert!(folds.contains(&"[\n  1,\n]"));
    let outline: Vec<_> = shown
        .outline
        .iter()
        .map(|n| (n.name.as_str(), n.detail.as_deref(), n.children.len()))
        .collect();
    assert_eq!(outline, [("package", None, 3), ("bin", Some("tool"), 2)]);
    assert_eq!(shown.diagnostics, []);
}

#[test]
fn a_schema_the_file_names_checks_it() {
    let folder = tempfile::tempdir().expect("folder");
    let schema = json!({ "properties": { "a": { "type": "string" } }, "required": ["b"] });
    std::fs::write(folder.path().join("s.json"), schema.to_string()).expect("schema");
    let loader = Arc::new(Loader::new(Arc::new(Offline), None));
    let path = folder.path().join("a.toml");
    let problems = |text: &str| -> Vec<(&str, String)> {
        let shown = analyze(&loader, &Settings::default(), &path.to_string_lossy(), text);
        let one = |d: &crate::shown::Diagnostic| (d.key, text[d.start..d.end].to_string());
        shown.diagnostics.iter().map(one).collect()
    };
    assert_eq!(
        problems("#:schema s.json\na = 1\n"),
        [
            ("json.schema.required", "a".to_string()),
            ("json.schema.type", "1".to_string())
        ]
    );
    assert_eq!(problems("#:schema ./s.json\na = 'x'\nb = 2020-01-01\n"), []);
    assert_eq!(
        problems("#:schema none.json\na = 1\n"),
        [("json.schema.unavailable", "none.json".to_string())]
    );
}

#[test]
fn an_empty_place_is_marked_beside() {
    let text = "a = [1 2]\n";
    let shown = structure(text);
    let [problem] = &shown.diagnostics[..] else {
        panic!("one problem: {:?}", shown.diagnostics)
    };
    assert_eq!(&text[problem.start..problem.end], "1");
}
