use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use devforge_json_schema::{Loader, Remote, Settings};
use serde_json::json;

use super::{analyze, structure};

/// A network of canned answers; jobs run at once.
struct FakeRemote {
    answers: HashMap<String, String>,
    changes: AtomicUsize,
}

impl Remote for FakeRemote {
    fn fetch(&self, url: &str) -> Result<String, String> {
        self.answers
            .get(url)
            .cloned()
            .ok_or_else(|| "not found".to_string())
    }

    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }

    fn spawn(&self, job: Box<dyn FnOnce() + Send>) {
        job();
    }
}

fn remote(answers: &[(&str, serde_json::Value)]) -> Arc<FakeRemote> {
    let answers = answers.iter();
    let answers = answers.map(|(url, value)| ((*url).to_string(), value.to_string()));
    Arc::new(FakeRemote {
        answers: answers.collect(),
        changes: AtomicUsize::new(0),
    })
}

fn keys(structure: &devforge_json_ide::Structure) -> Vec<&'static str> {
    structure.diagnostics.iter().map(|d| d.key).collect()
}

#[test]
fn analyze_answers_the_structure_of_the_text() {
    let loader = Arc::new(Loader::new(remote(&[]), None));
    let off = Settings {
        mappings: vec![],
        download: false,
    };
    let answer = analyze(
        &loader,
        &off,
        json!({"path": "/p/a.json", "version": 1, "text": "{\"k\": 1}"}),
    )
    .expect("answers");
    assert_eq!(answer["outline"][0]["name"], "k");
    assert_eq!(answer["diagnostics"], json!([]));
    let error = analyze(&loader, &off, json!({"path": "/p/a.json"})).expect_err("no text");
    assert_eq!(error.code(), "plugin.params.invalid");
}

#[test]
fn a_remote_schema_checks_the_file_once_it_arrived() {
    let remote = remote(&[(
        "https://s.example/conf.json",
        json!({"properties": {"port": {"type": "integer"}}, "allowComments": true}),
    )]);
    let loader = Arc::new(Loader::new(remote.clone(), None));
    let settings = Settings {
        mappings: vec![(
            vec!["conf.json".into()],
            "https://s.example/conf.json".into(),
        )],
        download: true,
    };
    let text = "// the port\n{\"port\": \"80\"}";
    // The fake network answers at once, so the schema is there for the first analysis.
    assert_eq!(
        keys(&structure(&loader, &settings, "/p/conf.json", text, false)),
        ["json.schema.type"]
    );
    assert_eq!(remote.changes.load(Ordering::SeqCst), 1);
    // Injected JSON is not matched by its host's path, so only its comment is a problem.
    assert_eq!(
        keys(&structure(&loader, &settings, "/p/conf.json", text, true)),
        ["json.comment-not-allowed"]
    );
}

#[test]
fn local_references_are_loaded_in_the_same_analysis() {
    let dir = tempfile::tempdir().expect("temp");
    std::fs::write(
        dir.path().join("main.json"),
        json!({"properties": {"a": {"$ref": "part.json"}}}).to_string(),
    )
    .expect("write");
    std::fs::write(
        dir.path().join("part.json"),
        json!({"type": "string"}).to_string(),
    )
    .expect("write");
    let loader = Arc::new(Loader::new(remote(&[]), None));
    let off = Settings {
        mappings: vec![],
        download: false,
    };
    let path = dir.path().join("data.json").display().to_string();
    let text = "{\"$schema\": \"./main.json\", \"a\": 1}";
    assert_eq!(
        keys(&structure(&loader, &off, &path, text, false)),
        ["json.schema.type"]
    );
}

#[test]
fn a_declared_schema_that_cannot_be_had_is_reported() {
    let loader = Arc::new(Loader::new(remote(&[]), None));
    let off = Settings {
        mappings: vec![],
        download: false,
    };
    let text = "{\"$schema\": \"./missing.json\"}";
    let found = structure(&loader, &off, "/no/where/a.json", text, false);
    assert_eq!(keys(&found), ["json.schema.unavailable"]);
    assert_eq!(
        &text[found.diagnostics[0].start..found.diagnostics[0].end],
        "\"./missing.json\""
    );
}

#[test]
fn comments_are_fine_where_the_kind_of_file_allows_them() {
    let loader = Arc::new(Loader::new(remote(&[]), None));
    let off = Settings {
        mappings: vec![],
        download: false,
    };
    let text = "{\n  // c\n  \"a\": 1,\n}";
    assert_eq!(
        keys(&structure(&loader, &off, "/p/a.json", text, false)),
        ["json.comment-not-allowed", "json.trailing-comma"]
    );
    assert!(
        keys(&structure(
            &loader,
            &off,
            "/p/tsconfig.app.json",
            text,
            false
        ))
        .is_empty()
    );
    assert!(keys(&structure(&loader, &off, "/p/a.jsonc", text, false)).is_empty());
}

#[test]
fn every_problem_the_front_end_reports_has_an_english_message() {
    let messages: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../../locales/en.json")).expect("locales");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut codes = Vec::new();
    for file in [
        "json-parser/src/lexer.rs",
        "json-parser/src/grammar.rs",
        "json-ide/src/lib.rs",
        "json-ide/src/format.rs",
        "../../crates/lang/devforge-json-schema/src/validate.rs",
        "backend/src/lib.rs",
    ] {
        let text = std::fs::read_to_string(root.join(file)).expect("source");
        for piece in text.split('"').skip(1).step_by(2) {
            let setting = matches!(
                piece,
                "json.schemas" | "json.schemaDownload" | "json.indentSize"
            );
            if piece.starts_with("json.")
                && !setting
                && !piece.contains(' ')
                && !piece.ends_with(".rs")
            {
                codes.push(piece.to_string());
            }
        }
    }
    assert!(codes.len() >= 30, "found the codes: {codes:?}");
    for code in codes {
        assert!(
            messages.contains_key(&code),
            "no English message for {code}"
        );
    }
}

#[test]
fn a_file_is_formatted_or_says_why_not() {
    let indent = super::indent(&serde_json::Map::new());
    let format =
        |text: &str| super::format(serde_json::json!({ "text": text }), indent).expect("answer");
    assert_eq!(
        format("{\"a\":1}"),
        serde_json::json!({ "text": "{\n  \"a\": 1\n}\n" })
    );
    assert_eq!(
        format("{"),
        serde_json::json!({ "reason": "json.format.syntax-errors" })
    );
}

#[test]
fn a_level_is_a_tab_where_the_project_says_so() {
    let text = "{\n  \"a\": [\n    \"x  y\"\n  ]\n}\n";
    assert_eq!(
        super::with_tabs(text, 2),
        "{\n\t\"a\": [\n\t\t\"x  y\"\n\t]\n}\n"
    );
}
