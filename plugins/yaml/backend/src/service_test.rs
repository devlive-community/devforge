use std::sync::Arc;

use devforge_json_schema::{Loader, Remote, Settings};
use serde_json::{Value, json};

use super::{Asked, complete, declared, hover, problems};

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

/// Asks `question` at the `|` of `text` (at its beginning without one), a file whose schema
/// is `s.json` beside it.
fn asked<T>(text: &str, question: impl Fn(&Asked<'_>) -> T) -> T {
    let folder = tempfile::tempdir().expect("folder");
    let schema = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["on"],
        "properties": {
            "name": { "type": "string", "description": "What it is called" },
            "on": { "type": ["array", "string"], "items": { "enum": ["push", "yes", 3] } },
            "jobs": { "type": "object", "additionalProperties": { "$ref": "#/definitions/job" } },
        },
        "definitions": { "job": { "type": "object", "properties": {
            "runs-on": { "type": "string", "enum": ["linux", "macos"] },
            "steps": { "type": "array", "items": { "type": "object", "properties": {
                "run": { "type": "string" }, "with": { "type": "object" },
            } } },
            "needs": { "type": "boolean" },
        } } },
    });
    std::fs::write(folder.path().join("s.json"), schema.to_string()).expect("schema");
    let offset = text.find('|').unwrap_or(0);
    let settings = Settings {
        mappings: vec![(vec!["*.yml".into()], "s.json".into())],
        download: false,
    };
    question(&Asked {
        loader: &Arc::new(Loader::new(Arc::new(Offline), None)),
        settings: &settings,
        path: &folder.path().join("a.yml").to_string_lossy(),
        text: &text.replacen('|', "", 1),
        offset,
        indent: 2,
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
        inserts("|"),
        ["\"on\": ${1}", "jobs:\n  ${1}", "name: ${1}"].map(|s| s.replace("\"on\"", "on"))
    );
    assert_eq!(
        inserts("on: push\njobs:\n  a:\n    needs: true\n    |\n"),
        ["runs-on: ${1}", "steps:\n  - ${1}"]
    );
    assert_eq!(inserts("jobs:\n  a:\n    runs-on: |\n"), ["linux", "macos"]);
    assert_eq!(inserts("jobs:\n  a:\n    needs: |\n"), ["true", "false"]);
    assert_eq!(inserts("on:\n  - |\n"), ["push", "yes", "3"]);
}

#[test]
fn an_entry_in_an_item_goes_below_its_first_key() {
    assert_eq!(
        inserts("jobs:\n  a:\n    steps:\n      - |\n"),
        ["run: ${1}", "with:\n    ${1}"]
    );
    assert_eq!(inserts("jobs: { a: { | } }\n")[2], "steps: [${1}]");
}

#[test]
fn what_the_schema_does_not_allow_is_shown_where_it_is() {
    let text = "nam: x\njobs:\n  a:\n    runs-on: windows\n    needs: maybe\n";
    let found = asked(text, problems);
    let shown: Vec<_> = found
        .iter()
        .map(|p| (p.key, &text[p.start..p.end]))
        .collect();
    assert!(
        shown.contains(&("json.schema.enum", "windows")),
        "{shown:?}"
    );
    assert!(shown.contains(&("json.schema.type", "maybe")), "{shown:?}");
    assert!(
        shown.contains(&("json.schema.property-not-allowed", "nam")),
        "{shown:?}"
    );
    assert!(shown.iter().any(|(key, _)| *key == "json.schema.required"));
    assert_eq!(asked("on: push\n", problems), []);
}

#[test]
fn hover_tells_what_a_key_is_for() {
    let (markdown, span) = asked("na|me: x\n", hover).expect("told");
    assert_eq!(markdown, "`name`: string\n\nWhat it is called");
    assert_eq!((span.start, span.end), (0, 4));
}

#[test]
fn a_file_names_its_schema_in_a_comment_before_its_value() {
    let text = "# About\n# yaml-language-server: $schema=./s.json\na: 1\n";
    let (url, at) = declared(text).expect("named");
    assert_eq!(url, "./s.json");
    assert_eq!(&text[at.start..at.end], "./s.json");
    assert_eq!(declared("a: 1\n# yaml-language-server: $schema=x\n"), None);
}

#[test]
#[ignore = "reads the public schemas at DEVFORGE_REAL"]
fn real_files_have_no_false_problems() {
    let folder = std::path::PathBuf::from(std::env::var("DEVFORGE_REAL").expect("folder"));
    for (file, schema) in [
        ("docker-compose.yml", "compose.json"),
        ("ci.yml", "wf.json"),
    ] {
        let path = folder.join(file);
        let text = std::fs::read_to_string(&path).expect("text");
        let settings = Settings {
            mappings: vec![(vec!["*.yml".into()], schema.into())],
            download: false,
        };
        let found = problems(&Asked {
            loader: &Arc::new(Loader::new(Arc::new(Offline), None)),
            settings: &settings,
            path: &path.to_string_lossy(),
            text: &text,
            offset: 0,
            indent: 2,
        });
        let shown: Vec<_> = found.iter().map(|p| &text[p.start..p.end]).collect();
        let expected: &[&str] = if file == "ci.yml" { &[] } else { &["bogus"] };
        assert_eq!(shown, expected, "{file}: {found:?}");
    }
}
