use devforge_base::{Error, PluginId};
use serde_json::json;

use super::{ACTIONS, ApplyParams, GENERATE, Generators, TextEdit};
use crate::documents::Documents;
use crate::structure::ProviderDef;

fn def() -> ProviderDef {
    ProviderDef {
        plugin: PluginId::parse("com.example.sample").expect("id"),
        language: String::new(),
        implementation: "generate".into(),
        extensions: vec![".sample".into()],
        filenames: Vec::new(),
        within: None,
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

fn apply(id: devforge_core::DocumentId, version: u64, offset: usize) -> ApplyParams {
    ApplyParams {
        id,
        version,
        offset,
        action: "getter".into(),
        members: vec!["name".into()],
    }
}

#[test]
fn a_generator_lists_its_actions_at_a_byte_offset() {
    // "é" is two bytes and one UTF-16 unit.
    let (_dir, documents, id) = open("a.sample", "é {\n}\n");
    let generators = Generators::default();
    generators.add(def());
    generators.set_caller(|plugin, implementation, method, args| {
        assert_eq!(
            (plugin.as_str(), implementation, method),
            ("com.example.sample", "generate", ACTIONS)
        );
        assert_eq!(args["offset"], 5);
        Ok(json!([
            {"id": "getter", "title": "sample.getter", "members": [
                {"id": "name", "label": "name", "detail": "String", "selected": true},
            ]},
            {"id": "toString", "title": "sample.toString"},
        ]))
    });
    let found = generators.actions(&documents, id, 4).expect("actions");
    assert_eq!(
        found.plugin.as_ref().map(PluginId::as_str),
        Some("com.example.sample")
    );
    assert_eq!(found.actions.len(), 2);
    assert_eq!(found.actions[0].members.as_ref().map(Vec::len), Some(1));
    assert!(found.actions[1].members.is_none());

    // A file no plugin generates code in.
    let (_other, documents, other) = open("a.txt", "x");
    let none = generators.actions(&documents, other, 0).expect("none");
    assert_eq!((none.plugin, none.actions.len()), (None, 0));
}

#[test]
fn generated_edits_come_back_in_utf16_for_the_version_asked() {
    let text = "é {\n}\n";
    let (_dir, documents, id) = open("a.sample", text);
    let version = documents.get(id).expect("doc").version;
    let generators = Generators::default();
    generators.add(def());
    generators.set_caller(|_, _, method, args| {
        assert_eq!(method, GENERATE);
        assert_eq!(
            (args["action"].as_str(), args["members"].clone()),
            (Some("getter"), json!(["name"]))
        );
        // After "é {", then an import at the start.
        Ok(json!({
            "edits": [
                {"start": 0, "end": 0, "text": "use x;\n"},
                {"start": 4, "end": 4, "text": "\n  get() {}"},
            ],
            "cursor": 15,
        }))
    });
    let generated = generators
        .generate(&documents, &apply(id, version, 3))
        .expect("generated");
    assert_eq!(
        generated.edits,
        [
            TextEdit {
                from: 0,
                to: 0,
                insert: "use x;\n".into()
            },
            TextEdit {
                from: 3,
                to: 3,
                insert: "\n  get() {}".into()
            },
        ]
    );
    // Byte 15 of "use x;\né {\n  get() {}" is after "get", 14 in UTF-16.
    assert_eq!(generated.cursor, Some(14));
    assert_eq!(
        documents.get(id).expect("doc").text,
        text,
        "the page makes the change"
    );

    // The document moved on: nothing is generated.
    let stale = generators
        .generate(&documents, &apply(id, version + 1, 3))
        .expect("stale");
    assert!(stale.edits.is_empty());
}

#[test]
fn edits_out_of_order_or_off_the_text_are_refused() {
    let (_dir, documents, id) = open("a.sample", "é");
    let version = documents.get(id).expect("doc").version;
    let generators = Generators::default();
    generators.add(def());
    let answers = std::sync::Mutex::new(vec![
        json!({"reason": "sample.nothing"}),
        json!({"edits": [{"start": 1, "end": 1, "text": "x"}]}),
        json!({"edits": [{"start": 2, "end": 2, "text": "a"}, {"start": 0, "end": 0, "text": "b"}]}),
    ]);
    generators.set_caller(move |_, _, _, _| {
        answers
            .lock()
            .expect("answers")
            .pop()
            .ok_or_else(|| Error::new("none"))
    });
    for _ in 0..2 {
        let error = generators
            .generate(&documents, &apply(id, version, 0))
            .expect_err("refused");
        assert_eq!(error.code(), "generate.answer-invalid");
    }
    let declined = generators
        .generate(&documents, &apply(id, version, 0))
        .expect("declined");
    assert_eq!(declined.reason.as_deref(), Some("sample.nothing"));
    assert!(declined.edits.is_empty());
}
