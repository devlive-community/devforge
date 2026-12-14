use std::path::{Path, PathBuf};

use devforge_base::PluginId;
use devforge_plugin_manifest::Manifest;
use serde_json::json;

use super::{ServedDocument, byte_offset, hover, place_params, service_def, targets, utf16_offset};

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
            json!({ "capabilities": ["completion"] }),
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
    };
    let params = place_params(&document, 4);
    assert_eq!(params["offset"], json!(7));
    assert_eq!(params["version"], json!(3));
    assert_eq!(params["text"], json!(text));
}

#[test]
fn answers_become_places_in_the_target_files() {
    let plugin = PluginId::parse("com.example.native").expect("id");
    let text_of = |path: &Path| match path.to_str() {
        Some("/p/A.java") => Some("class A {\n  int é;\n}\n".to_string()),
        _ => None,
    };
    // `é` starts at byte 16 (line 1, character 6) and ends at byte 18 (character 7).
    let answer = json!([
        { "path": "/p/A.java", "start": 16, "end": 18 },
        { "path": "/p/Gone.java", "start": 0, "end": 1 },
        { "path": "/p/A.java", "start": 17, "end": 18 },
        { "path": "relative/A.java", "start": 0, "end": 1 },
        { "path": "/p/A.java", "start": 5, "end": 2 },
    ]);
    let found = targets(&plugin, &answer, text_of).expect("targets");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].path, PathBuf::from("/p/A.java"));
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
