use std::path::{Path, PathBuf};

use devforge_base::PluginId;
use devforge_plugin_manifest::Manifest;
use serde_json::json;

use super::{
    ServedDocument, byte_offset, completion_params, completions, hover, place_params, service_def,
    targets, utf16_offset,
};

fn manifest() -> Manifest {
    Manifest::parse(
        r#"
schema = 1
[plugin]
id = "com.example.native"
name = "plugin.name"
version = "0.1.0"
runtime = "process"
entry = "bin/native"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest")
}

#[test]
fn services_are_declared_for_files_and_known_capabilities() {
    let def = service_def(
        &manifest(),
        &json!({
            "id": "java",
            "language": "java",
            "impl": "java",
            "extensions": [".java"],
            "capabilities": ["definition"],
        }),
    )
    .expect("service");
    assert_eq!(def.provider(), "com.example.native/java");
    assert!(def.answers("definition"));
    assert!(!def.answers("hover"));
    assert!(def.takes(Path::new("/p/src/Main.JAVA")));
    assert!(!def.takes(Path::new("/p/.java")));
    assert_eq!(def.plugin_name, "plugin.name");

    let base = json!({ "id": "java", "language": "java", "impl": "java", "extensions": [".java"] });
    for (change, reason) in [
        (
            json!({ "capabilities": ["codeLens"] }),
            "unknown capability",
        ),
        (json!({ "capabilities": [] }), "no capabilities"),
        (
            json!({ "capabilities": ["definition"], "extensions": [] }),
            "no extensions",
        ),
        (
            json!({ "capabilities": ["definition"], "id": "" }),
            "must not be empty",
        ),
    ] {
        let mut payload = base.clone();
        for (key, value) in change.as_object().expect("object") {
            payload[key] = value.clone();
        }
        let error = service_def(&manifest(), &payload).expect_err(reason);
        assert_eq!(error.code(), "plugin.contribution.invalid");
        assert!(format!("{error:?}").contains(reason), "{error:?}");
    }
}

#[test]
fn offsets_go_between_the_page_and_bytes() {
    // "é" is 2 bytes and 1 unit; "😀" is 4 bytes and 2 units.
    let text = "aé😀b";
    assert_eq!(byte_offset(text, 0), 0);
    assert_eq!(byte_offset(text, 2), 3);
    assert_eq!(byte_offset(text, 3), 3, "inside a character: its start");
    assert_eq!(byte_offset(text, 4), 7);
    assert_eq!(byte_offset(text, 99), text.len());
    assert_eq!(utf16_offset(text, 3), Some(2));
    assert_eq!(utf16_offset(text, 7), Some(4));
    assert_eq!(utf16_offset(text, 2), None, "inside a character");
    assert_eq!(utf16_offset(text, 99), None);

    let document = ServedDocument {
        path: PathBuf::from("/p/A.java"),
        version: 3,
        text: text.to_string(),
        host: None,
    };
    let params = place_params(&document, 4);
    assert_eq!(params["offset"], json!(7));
    assert_eq!(params["version"], json!(3));
    assert_eq!(params["text"], json!(text));
}

#[test]
fn answers_become_places_in_the_target_files() {
    let plugin = PluginId::parse("com.example.native").expect("id");
    // An absolute path on every system.
    let at = |name: &str| format!("{}/p/{name}", if cfg!(windows) { "C:" } else { "" });
    let a = at("A.java");
    let text_of =
        |path: &Path| (path == Path::new(&a)).then(|| "class A {\n  int é;\n}\n".to_string());
    // `é` starts at byte 16 (line 1, character 6) and ends at byte 18 (character 7).
    let answer = json!([
        { "path": a, "start": 16, "end": 18 },
        { "path": at("Gone.java"), "start": 0, "end": 1 },
        { "path": a, "start": 17, "end": 18 },
        { "path": "relative/A.java", "start": 0, "end": 1 },
        { "path": a, "start": 5, "end": 2 },
    ]);
    let found = targets(&plugin, &answer, text_of).expect("targets");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].path, PathBuf::from(&a));
    let range = found[0].range;
    assert_eq!((range.start.line, range.start.character), (1, 6));
    assert_eq!((range.end.line, range.end.character), (1, 7));

    let error = targets(&plugin, &json!({ "not": "a list" }), text_of).expect_err("shape");
    assert_eq!(error.code(), "language.service.answer");
}

#[test]
fn hovers_say_what_they_are_about_in_the_page_s_offsets() {
    let plugin = PluginId::parse("com.example.native").expect("id");
    let document = ServedDocument {
        path: PathBuf::from("/p/A.java"),
        version: 1,
        text: "héllo wörld".to_string(),
        host: None,
    };
    // "wörld": bytes 7 to 13, UTF-16 6 to 11.
    let found = hover(
        &plugin,
        &document,
        &json!({ "markdown": "**wörld**", "start": 7, "end": 13 }),
    )
    .expect("answer")
    .expect("hover");
    assert_eq!(found.markdown, "**wörld**");
    assert_eq!((found.from, found.to), (Some(6), Some(11)));

    let unranged = hover(&plugin, &document, &json!({ "markdown": "x", "start": 2 }))
        .expect("answer")
        .expect("hover");
    assert_eq!((unranged.from, unranged.to), (None, None));
    // Inside "é": no range rather than a wrong one.
    let inside = hover(
        &plugin,
        &document,
        &json!({ "markdown": "x", "start": 2, "end": 3 }),
    )
    .expect("answer")
    .expect("hover");
    assert_eq!((inside.from, inside.to), (None, None));

    assert!(
        hover(&plugin, &document, &json!(null))
            .expect("null")
            .is_none()
    );
    assert!(
        hover(&plugin, &document, &json!({ "markdown": " " }))
            .expect("blank")
            .is_none()
    );
    assert!(hover(&plugin, &document, &json!({ "text": "x" })).is_err());
}

#[test]
fn completions_replace_the_word_before_the_offset_unless_they_say() {
    let plugin = PluginId::parse("com.example.native").expect("id");
    let document = ServedDocument {
        path: PathBuf::from("/p/A.java"),
        version: 2,
        text: "é.siz x".to_string(),
        host: None,
    };
    // After "siz": UTF-16 5, byte 6.
    let params = completion_params(&document, 5, Some("."));
    assert_eq!(
        (params["offset"].clone(), params["trigger"].clone()),
        (json!(6), json!("."))
    );
    assert_eq!(
        completion_params(&document, 5, None)["trigger"],
        json!(null)
    );

    let found = completions(
        &plugin,
        &document,
        5,
        &json!({
            "items": [
                { "label": "size", "kind": "method", "detail": "int", "insert": "size()" },
                { "label": "sizes", "kind": "spaceship", "deprecated": true },
                { "label": "whole", "start": 0, "end": 6, "sort": "0" },
                { "label": "elsewhere", "start": 7, "end": 8 },
                { "label": "inside", "start": 1, "end": 6 },
            ],
            "incomplete": true,
        }),
    )
    .expect("answer");
    assert!(found.incomplete);
    let items: Vec<_> = found
        .items
        .iter()
        .map(|i| {
            (
                i.label.as_str(),
                i.kind,
                i.from,
                i.to,
                i.insert.as_str(),
                i.sort.as_str(),
            )
        })
        .collect();
    assert_eq!(
        items,
        [
            ("size", Some("method"), 2, 5, "size()", "0"),
            ("sizes", None, 2, 5, "sizes", "1"),
            ("whole", None, 0, 5, "whole", "0"),
        ],
        "the service's order; ranges not reaching the offset or inside a character left out"
    );
    assert!(found.items[1].deprecated);
    assert_eq!(found.items[0].filter, "size");
    assert!(completions(&plugin, &document, 5, &json!({ "list": [] })).is_err());
    let snippet = completions(
        &plugin,
        &document,
        5,
        &json!({ "items": [{ "label": "par", "insert": "(${0})", "snippet": true }] }),
    )
    .expect("snippet");
    assert!(snippet.items[0].snippet);
    // Edits elsewhere come along, in UTF-16; an item with one outside the text is left out.
    let imports = completions(
        &plugin,
        &document,
        5,
        &json!({ "items": [
            { "label": "List", "edits": [{ "start": 0, "end": 0, "insert": "import x;\n" }] },
            { "label": "Lost", "edits": [{ "start": 2, "end": 99, "insert": "" }] },
        ] }),
    )
    .expect("edits");
    assert_eq!(imports.items.len(), 1);
    let edit = &imports.items[0].additional_edits[0];
    assert_eq!(
        (edit.from, edit.to, edit.insert.as_str()),
        (0, 0, "import x;\n")
    );
    assert!(!found.items[0].snippet);
}
