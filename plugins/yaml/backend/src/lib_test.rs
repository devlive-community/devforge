use serde_json::json;

use std::sync::Arc;

use devforge_json_schema::{Loader, Remote, Settings};

struct Offline;

impl Remote for Offline {
    fn fetch(&self, _: &str) -> Result<String, String> {
        Err("no network".to_string())
    }

    fn changed(&self) {}

    fn spawn(&self, job: Box<dyn FnOnce() + Send>) {
        job();
    }
}

fn analyze(args: serde_json::Value) -> devforge_base::Result<serde_json::Value> {
    let loader = Arc::new(Loader::new(Arc::new(Offline), None));
    super::answer(&loader, &Settings::default(), 2, "analyze", args)
}

#[test]
fn analyze_answers_the_structure_of_the_text() {
    let answer =
        analyze(json!({"path": "/p/a.yaml", "version": 1, "text": "k: v\n"})).expect("answers");
    assert_eq!(answer["outline"][0]["name"], "k");
    assert_eq!(answer["outline"][0]["detail"], "v");
    assert_eq!(answer["diagnostics"], json!([]));
}

#[test]
fn analyze_refuses_arguments_without_text() {
    let error = analyze(json!({"path": "/p/a.yaml"})).expect_err("no text");
    assert_eq!(error.code(), "plugin.params.invalid");
}

#[test]
fn every_problem_the_front_end_reports_has_an_english_message() {
    let messages: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../../locales/en.json")).expect("locales");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut codes = Vec::new();
    for file in [
        "yaml-parser/src/lexer.rs",
        "yaml-parser/src/grammar.rs",
        "yaml-ide/src/lib.rs",
    ] {
        let text = std::fs::read_to_string(root.join(file)).expect("source");
        for piece in text.split('"').skip(1).step_by(2) {
            if piece.starts_with("yaml.") && !piece.contains(' ') && !piece.ends_with(".rs") {
                codes.push(piece.to_string());
            }
        }
    }
    assert!(codes.len() >= 10, "found the codes: {codes:?}");
    for code in codes {
        assert!(
            messages.contains_key(&code),
            "no English message for {code}"
        );
    }
}

#[test]
fn analyze_marks_what_the_injectors_ask_for() {
    let answer = analyze(json!({
        "path": "/p/a.yaml",
        "text": "a.json: '[1]'\n",
        "injectors": [{"language": "json", "place": "value", "pattern": "*.json"}]
    }))
    .expect("answers");
    assert_eq!(
        answer["injections"],
        json!([{"language": "json", "pieces": [[9, 12]]}])
    );
    let plain = analyze(json!({"text": "a.json: '[1]'\n"})).expect("answers");
    assert!(plain.get("injections").is_none());
}

#[test]
fn a_file_is_formatted_or_says_why_not() {
    let indent = super::indent(&serde_json::Map::new());
    let format =
        |text: &str| super::format(serde_json::json!({ "text": text }), indent).expect("answer");
    assert_eq!(
        format("a:\n    b: 1\n"),
        serde_json::json!({ "text": "a:\n  b: 1\n" })
    );
    assert_eq!(
        format("a: ["),
        serde_json::json!({ "reason": "yaml.format.syntax-errors" })
    );
}
