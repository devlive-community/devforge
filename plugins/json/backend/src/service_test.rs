use std::sync::Arc;

use devforge_json_schema::{Loader, Remote, Settings};
use serde_json::{Value, json};

use super::{Asked, complete, hover};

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

/// Asks `question` at the `|` of `text`, a file whose schema is `s.json` beside it.
fn asked<T>(text: &str, question: impl Fn(&Asked<'_>) -> T) -> T {
    let folder = tempfile::tempdir().expect("folder");
    let schema = json!({
        "required": ["name"],
        "properties": {
            "name": { "type": "string", "description": "What it is called" },
            "files": { "type": "array", "items": { "enum": ["a", 1] } },
            "scripts": { "type": "object" },
            "private": { "type": "boolean" },
        },
    });
    std::fs::write(folder.path().join("s.json"), schema.to_string()).expect("schema");
    let settings = Settings {
        mappings: vec![(vec!["a.json".into()], "s.json".into())],
        download: false,
    };
    question(&Asked {
        loader: &Arc::new(Loader::new(Arc::new(Offline), None)),
        settings: &settings,
        path: &folder.path().join("a.json").to_string_lossy(),
        text: &text.replacen('|', "", 1),
        offset: text.find('|').expect("a mark"),
    })
}

fn inserts(text: &str) -> Vec<String> {
    let insert = |item: &Value| {
        let insert = item.get("insert").or(item.get("label"));
        insert
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    asked(text, complete).iter().map(insert).collect()
}

#[test]
fn keys_and_values_come_from_the_schema() {
    assert_eq!(
        inserts("{ | }"),
        [
            "\"name\": \"${1}\"",
            "\"files\": [${1}]",
            "\"private\": ${1}",
            "\"scripts\": \\{\n\t${1}\n\\}",
        ]
    );
    assert_eq!(
        inserts("{ \"name\": \"x\", \"files\": [], \"scripts\": {}, |\n\"other\": 1 }"),
        ["\"private\": ${1},"]
    );
    assert_eq!(inserts("{ \"private\": | }"), ["true", "false"]);
    assert_eq!(inserts("{ \"files\": [\"a|\"] }"), ["\"a\"", "1"]);
}

#[test]
fn hover_tells_what_a_key_is_for() {
    let (markdown, _) = asked("{ \"na|me\": 1 }", hover).expect("told");
    assert_eq!(markdown, "`name`: string\n\nWhat it is called");
}
