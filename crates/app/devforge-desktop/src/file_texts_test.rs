use devforge_base::PluginId;

use super::*;
use crate::file_editors::{FileEditorDef, Payload};

fn texts(version: &str) -> FileTexts {
    let editors = Arc::new(FileEditors::default());
    editors.add(FileEditorDef {
        plugin: PluginId::parse("com.example.sample").expect("id"),
        version: version.into(),
        payload: Payload {
            id: "sample".into(),
            title: "editor.sample".into(),
            extensions: vec![".sample".into()],
            binary: true,
            module: "ui/index.js".into(),
            text: Some("ui/text.js".into()),
        },
    });
    let mut texts = FileTexts::new(editors);
    texts.claim = Duration::from_millis(200);
    texts.read = Duration::from_millis(400);
    texts
}

/// Has two windows hear of what is wanted; the first to claim it answers with `answer`.
fn windows(texts: &Arc<FileTexts>, answer: fn() -> Value) -> Arc<Mutex<Vec<Value>>> {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let (reach, all) = (Arc::downgrade(texts), Arc::clone(&heard));
    texts.set_ask(move |wanted| {
        let texts = reach.upgrade().expect("texts");
        let id = wanted["id"].as_u64().expect("id");
        lock(&all).push(wanted);
        assert!(texts.claim(id));
        assert!(!texts.claim(id), "one window reads it");
        let mut given = answer();
        if given.is_null() {
            return;
        }
        given["id"] = json!(id);
        texts.answer(from_value(given).expect("answer"));
    });
    heard
}

#[test]
fn a_window_reads_a_document_once_until_it_changes() {
    let temp = tempfile::tempdir().expect("temp");
    let path = temp.path().join("A.Sample");
    std::fs::write(&path, b"\0one").expect("write");
    let texts = Arc::new(texts("1.0.0"));
    let heard = windows(&texts, || json!({ "text": "page one" }));
    let read = || {
        texts
            .of(&path, &|| false)
            .expect("known kind")
            .expect("text")
    };
    assert_eq!(&*read(), "page one");
    assert_eq!(&*read(), "page one");
    {
        let heard = lock(&heard);
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0]["module"], "ui/text.js");
        assert_eq!(heard[0]["size"], 4);
    }
    std::fs::write(&path, b"\0another").expect("write");
    read();
    assert_eq!(lock(&heard).len(), 2);
    assert!(texts.of(&temp.path().join("b.txt"), &|| false).is_none());
    assert!(
        texts
            .of(&temp.path().join("gone.sample"), &|| false)
            .is_none()
    );
}

#[test]
fn why_there_is_no_text_is_told() {
    let temp = tempfile::tempdir().expect("temp");
    let path = temp.path().join("a.sample");
    std::fs::write(&path, b"\0").expect("write");
    let code = |texts: &FileTexts, stopped: bool| {
        texts
            .of(&path, &|| stopped)
            .expect("known kind")
            .expect_err("no text")
            .to_string()
    };
    let alone = Arc::new(texts("1"));
    assert!(code(&alone, false).contains("file-text.no-window"));
    alone.set_ask(|_| {});
    assert!(code(&alone, false).contains("file-text.no-window"));
    assert!(
        alone
            .of(&path, &|| true)
            .expect("known kind")
            .expect_err("stopped")
            .is_cancelled()
    );
    let slow = Arc::new(texts("1"));
    windows(&slow, || Value::Null);
    assert!(code(&slow, false).contains("file-text.timeout"));
    let locked = Arc::new(texts("1"));
    windows(&locked, || json!({ "reason": "needs a password" }));
    let error = locked
        .of(&path, &|| false)
        .expect("known kind")
        .expect_err("locked");
    assert_eq!(error.code(), "file-text.failed");
    assert!(format!("{error:?}").contains("needs a password"));
    assert!(lock(&locked.waiting).asked.is_empty());
}
