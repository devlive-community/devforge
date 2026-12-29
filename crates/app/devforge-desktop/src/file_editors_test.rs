use std::sync::Mutex;

use serde_json::json;

use super::*;

fn sample() -> PluginId {
    PluginId::parse("com.example.sample").expect("id")
}

fn def(version: &str) -> FileEditorDef {
    FileEditorDef {
        plugin: sample(),
        version: version.into(),
        payload: Payload {
            id: "sample".into(),
            title: "editor.sample".into(),
            extensions: vec![".sample".into()],
            binary: false,
            module: "ui/sample/index.js".into(),
            text: None,
        },
    }
}

#[test]
fn windows_hear_of_editors_that_come_and_go() {
    let editors = FileEditors::default();
    let heard = Arc::new(Mutex::new(0));
    let count = Arc::clone(&heard);
    editors.on_change(move || *count.lock().expect("count") += 1);
    editors.add(def("1.0.0"));
    editors.add(def("1.0.0"));
    assert_eq!(*heard.lock().expect("count"), 1, "nothing new");
    editors.add(def("1.1.0"));
    let listed = to_value(&editors.list()).expect("value");
    assert_eq!(
        listed,
        json!([{
            "plugin": "com.example.sample", "version": "1.1.0", "id": "sample",
            "title": "editor.sample", "extensions": [".sample"], "module": "ui/sample/index.js",
            "binary": false,
        }])
    );
    editors.remove_plugin(&sample());
    editors.remove_plugin(&sample());
    assert_eq!(*heard.lock().expect("count"), 3);
}

#[test]
fn kinds_that_are_not_text_are_known_by_name() {
    let editors = FileEditors::default();
    let takes = |name: &str| editors.takes_bytes(std::path::Path::new(name));
    editors.add(def("1.0.0"));
    assert!(!takes("/a/b.sample"), "an editor of a text");
    let mut binary = def("1.0.0");
    binary.payload.binary = true;
    editors.add(binary);
    assert!(takes("/a/B.SAMPLE"));
    assert!(!takes("/a/b.other"));
}
