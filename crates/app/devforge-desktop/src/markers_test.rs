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
    let def = marker_def(&sample(), &json!({"id": "beans", "impl": "markers"})).expect("def");
    assert_eq!(def.id, "com.example.sample.beans");
    assert!(def.marks(Path::new("/p/A.anything")));
    let def = marker_def(
        &sample(),
        &json!({"id": "x", "impl": "m", "extensions": [".JAVA"]}),
    )
    .expect("def");
    assert!(def.marks(Path::new("/p/A.java")) && !def.marks(Path::new("/p/a.xml")));
    assert_eq!(
        marker_def(&sample(), &json!({"id": "x"}))
            .expect_err("no impl")
            .code(),
        "plugin.contribution.invalid"
    );
}

#[test]
fn markers_lead_to_places_in_open_documents_or_files() {
    let (dir, documents, id) = open("A.sample", "first\nsecond line\n");
    let other = dir.path().join("B.sample");
    std::fs::write(&other, "one\ntwo\n").expect("write");
    let markers = Markers::default();
    markers.add(marker_def(&sample(), &json!({"id": "m", "impl": "code"})).expect("def"));
    // A provider that fails leaves the others' markers.
    markers.add(marker_def(&sample(), &json!({"id": "broken", "impl": "broken"})).expect("def"));
    let (here, there) = (dir.path().join("A.sample"), other.clone());
    markers.set_caller(move |plugin, implementation, method, args| {
        assert_eq!(plugin.as_str(), "com.example.sample");
        assert_eq!(method, MARKERS);
        if implementation == "broken" {
            return Err(Error::new("sample.broken"));
        }
        assert_eq!(args["text"], "first\nsecond line\n");
        Ok(json!({ "markers": [
            { "line": 2, "icon": "leaf", "tooltip": "marker.bean", "params": { "name": "b" },
              "targets": [{ "path": there, "start": 4, "end": 7 },
                          { "path": here, "start": 0, "end": 5 }] },
            { "line": 1, "icon": "unknown", "tooltip": "marker.none",
              "targets": [{ "path": "/nowhere/C.sample", "start": 0, "end": 1 }] },
        ]}))
    });
    let found = markers.get(&documents, id).expect("markers");
    assert_eq!(found.len(), 1, "a marker with no place left is dropped");
    let marker = &found[0];
    assert_eq!((marker.line, marker.icon.as_str()), (2, "leaf"));
    assert_eq!(marker.params["name"], "b");
    assert_eq!(marker.targets[0].path, other);
    assert_eq!(marker.targets[0].range.start.line, 1);
    assert_eq!(marker.targets[1].range.end.character, 5);
}

#[test]
fn answers_are_checked() {
    let def = marker_def(&sample(), &json!({"id": "m", "impl": "code"})).expect("def");
    let none = |_: &Path| None;
    let error = markers_of(
        &def,
        json!({ "markers": [{ "line": 0, "tooltip": "t", "targets": [] }] }),
        &none,
    )
    .expect_err("line 0");
    assert_eq!(error.code(), "markers.answer-invalid");
    assert!(markers_of(&def, json!({ "lines": [] }), &none).is_err());
    let icon = markers_of(&def, json!({ "markers": [] }), &none).expect("empty");
    assert!(icon.is_empty());
}
