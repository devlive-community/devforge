use devforge_base::PluginId;
use serde_json::json;

use super::*;

fn sample() -> PluginId {
    PluginId::parse("com.example.sample").expect("id")
}

fn open(name: &str, text: &str) -> (tempfile::TempDir, Documents, DocumentId) {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join(name);
    std::fs::write(&file, text).expect("write");
    let documents = Documents::new().expect("documents");
    let id = documents.open("project-1", &file).expect("open").id;
    (dir, documents, id)
}

#[test]
fn contributions_are_read_and_qualified() {
    let def = annotator_def(
        &sample(),
        &json!({"id": "blame", "title": "annotator.blame", "impl": "annotate"}),
    )
    .expect("def");
    assert_eq!(def.id, "com.example.sample.blame");
    assert!(def.extensions.is_empty());
    assert_eq!(
        annotator_def(&sample(), &json!({"id": "x", "impl": "a"}))
            .expect_err("no title")
            .code(),
        "plugin.contribution.invalid"
    );
}

#[test]
fn annotators_without_endings_annotate_every_file() {
    let annotators = Annotators::default();
    annotators.add(
        annotator_def(&sample(), &json!({"id": "all", "title": "t", "impl": "a"})).expect("def"),
    );
    annotators.add(
        annotator_def(
            &sample(),
            &json!({"id": "xml", "title": "t", "impl": "a", "extensions": [".XML"]}),
        )
        .expect("def"),
    );
    let ids = |path: &str| -> Vec<String> {
        annotators
            .for_path(Path::new(path))
            .into_iter()
            .map(|info| info.id)
            .collect()
    };
    assert_eq!(ids("/p/a.java"), ["com.example.sample.all"]);
    assert_eq!(ids("/p/pom.xml").len(), 2);
    annotators.remove_plugin(&sample());
    assert!(ids("/p/a.java").is_empty());
}

#[test]
fn the_annotator_gets_the_text_as_the_editor_has_it() {
    let (_dir, documents, id) = open("a.txt", "one\ntwo\n");
    let annotators = Annotators::default();
    annotators.add(
        annotator_def(
            &sample(),
            &json!({"id": "blame", "title": "t", "impl": "annotate", "inline": true}),
        )
        .expect("def"),
    );
    annotators.set_caller(|plugin, implementation, method, args| {
        assert_eq!(
            (plugin.as_str(), implementation, method),
            ("com.example.sample", "annotate", ANNOTATE)
        );
        assert_eq!(args["text"], "one\ntwo\n");
        Ok(json!({"lines": [
            {"line": 1, "text": "ann 2026-12-01", "key": "abc", "tooltip": "first"},
            {"line": 2, "text": "ann 2026-12-01", "key": "abc"},
        ]}))
    });
    let listed = annotators.list(&documents, id).expect("list");
    assert_eq!(listed.len(), 1);
    assert!(listed[0].inline);
    let got = annotators
        .get(&documents, id, "com.example.sample.blame")
        .expect("get");
    assert_eq!(got.lines.len(), 2);
    assert_eq!(got.lines[0].tooltip.as_deref(), Some("first"));
    assert_eq!(
        annotators
            .get(&documents, id, "com.example.sample.other")
            .expect_err("unknown")
            .code(),
        "annotations.unknown"
    );
}

#[test]
fn answers_are_checked() {
    let (_dir, documents, id) = open("a.txt", "one\n");
    let annotators = Annotators::default();
    annotators.add(
        annotator_def(
            &sample(),
            &json!({"id": "blame", "title": "t", "impl": "annotate", "inline": true}),
        )
        .expect("def"),
    );
    annotators.set_caller(|_, _, _, args| {
        Ok(
            if args["path"].as_str().is_some_and(|p| p.ends_with("a.txt")) {
                json!({"lines": [{"line": 0, "text": "x"}]})
            } else {
                json!({})
            },
        )
    });
    assert_eq!(
        annotators
            .get(&documents, id, "com.example.sample.blame")
            .expect_err("line 0")
            .code(),
        "annotations.answer-invalid"
    );
}

#[test]
fn a_reason_says_why_there_are_none() {
    let (_dir, documents, id) = open("a.txt", "one\n");
    let annotators = Annotators::default();
    annotators.add(
        annotator_def(
            &sample(),
            &json!({"id": "blame", "title": "t", "impl": "annotate", "inline": true}),
        )
        .expect("def"),
    );
    annotators.set_caller(|_, _, _, _| Ok(json!({"reason": "blame.untracked"})));
    let got = annotators
        .get(&documents, id, "com.example.sample.blame")
        .expect("get");
    assert!(got.lines.is_empty());
    assert_eq!(got.reason.as_deref(), Some("blame.untracked"));
}
