use std::sync::{Arc, Mutex};

use devforge_base::{Error, PluginId};
use devforge_vfs::{LineSeparator, TextFormat};
use serde_json::{Value, json};

use super::{FileStyle, FileStyles, style_def};
use crate::documents::Documents;

fn style(answer: Value) -> FileStyle {
    serde_json::from_value(answer).expect("style")
}

/// Styles from a plugin whose rules are in `.rules` files and which answers `answer`.
fn styles(answer: Result<Value, &'static str>) -> (Arc<FileStyles>, Arc<Mutex<usize>>) {
    let plugin = PluginId::parse("com.example.rules").expect("id");
    let styles = Arc::new(FileStyles::default());
    let payload = json!({ "id": "rules", "impl": "rules", "sources": [".rules"] });
    styles.add(style_def(&plugin, &payload).expect("def"));
    let calls = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&calls);
    styles.set_caller(move |_, _, method, _| {
        assert_eq!(method, "style");
        *counted.lock().expect("lock") += 1;
        answer.clone().map_err(Error::new)
    });
    (styles, calls)
}

#[test]
fn text_is_trimmed_and_ended_as_the_style_says() {
    let both = style(json!({ "trimTrailingWhitespace": true, "finalNewline": true }));
    let styled = |style: &FileStyle, text: &str| {
        let mut styled = text.to_string();
        for (range, insert) in style.edits(text).into_iter().rev() {
            styled.replace_range(range, &insert);
        }
        styled
    };
    assert_eq!(styled(&both, "a  \n\t\n  b\t"), "a\n\n  b\n");
    assert_eq!(styled(&both, "a\n"), "a\n");
    assert_eq!(styled(&both, "a\n  "), "a\n");
    assert_eq!(styled(&both, ""), "");
    let neither = style(json!({ "trimTrailingWhitespace": false, "finalNewline": false }));
    assert!(neither.edits("a \n").is_empty());
    assert!(neither.edits("a").is_empty());
}

#[test]
fn an_encoding_that_was_guessed_is_kept() {
    let wanted = style(json!({ "encoding": "UTF-8", "bom": true, "lineSeparator": "crLf" }));
    let stored = wanted.format(&TextFormat::default());
    assert_eq!(
        (stored.bom, stored.line_separator),
        (true, LineSeparator::CrLf)
    );
    let guessed = TextFormat {
        encoding: "GBK".into(),
        ..TextFormat::default()
    };
    let stored = wanted.format(&guessed);
    assert_eq!((stored.encoding.as_str(), stored.bom), ("GBK", false));
}

#[test]
fn a_plugin_is_asked_only_where_its_rules_are() {
    let (styles, calls) = styles(Ok(json!({ "tabs": false, "size": 2 })));
    let dir = tempfile::tempdir().expect("temp");
    let inner = dir.path().join("a/b");
    std::fs::create_dir_all(&inner).expect("folders");
    assert_eq!(styles.of(&inner.join("x.txt")), FileStyle::default());
    assert_eq!(*calls.lock().expect("lock"), 0);
    std::fs::write(dir.path().join(".rules"), "").expect("write");
    let found = styles.of(&inner.join("x.txt")).indentation;
    assert_eq!((found.tabs, found.size), (Some(false), Some(2)));
}

/// `text` typed into a new file beside rules, with how it is stored after `save`.
fn saved(
    answer: Result<Value, &'static str>,
    text: &str,
    save: impl Fn(&Documents, devforge_core::DocumentId),
) -> String {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("x.txt");
    std::fs::write(dir.path().join(".rules"), "").expect("write");
    std::fs::write(&file, text).expect("write");
    let documents = Documents::new().expect("documents");
    documents.set_styles(styles(answer).0);
    let id = documents.open("project-1", &file).expect("open").id;
    save(&documents, id);
    std::fs::read_to_string(&file).expect("read")
}

fn typed(documents: &Documents, id: devforge_core::DocumentId) {
    let version = documents.manager().snapshot(id).expect("open").version;
    documents
        .replace_text(id, version, "new  \nlast")
        .expect("edit");
}

const ALL: fn() -> Result<Value, &'static str> =
    || Ok(json!({ "trimTrailingWhitespace": true, "finalNewline": true, "lineSeparator": "crLf" }));

#[test]
fn an_edited_file_is_saved_in_its_style() {
    let text = saved(ALL(), "old", |documents, id| {
        typed(documents, id);
        documents.save(id).expect("save");
        assert!(!documents.manager().snapshot(id).expect("open").dirty);
    });
    assert_eq!(text, "new\r\nlast\r\n");
}

#[test]
fn a_file_without_changes_is_left_alone() {
    let text = saved(ALL(), "old  ", |documents, id| {
        documents.save(id).expect("save");
    });
    assert_eq!(text, "old  ");
}

#[test]
fn a_file_is_saved_when_its_style_cannot_be_told() {
    let text = saved(Err("sample.broken"), "old", |documents, id| {
        typed(documents, id);
        documents.save(id).expect("save");
    });
    assert_eq!(text, "new  \nlast");
}

#[test]
fn what_is_being_typed_is_styled_once_the_user_turns_away() {
    let text = saved(ALL(), "old", |documents, id| {
        typed(documents, id);
        documents
            .save_unasked("project-1", None, true)
            .expect("save");
        let now = documents.manager().snapshot(id).expect("open");
        assert_eq!(
            (now.text.to_string().as_str(), now.dirty),
            ("new  \nlast", false)
        );
        documents
            .save_unasked("project-1", None, false)
            .expect("save");
    });
    assert_eq!(text, "new\r\nlast\r\n");
}

#[test]
fn what_is_typed_while_the_plugin_answers_is_styled_too() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("x.txt");
    std::fs::write(dir.path().join(".rules"), "").expect("write");
    std::fs::write(&file, "old").expect("write");
    let documents = Arc::new(Documents::new().expect("documents"));
    let styles = Arc::new(FileStyles::default());
    let plugin = PluginId::parse("com.example.rules").expect("id");
    let payload = json!({ "id": "rules", "impl": "rules", "sources": [".rules"] });
    styles.add(style_def(&plugin, &payload).expect("def"));
    let id = documents.open("project-1", &file).expect("open").id;
    typed(&documents, id);
    let typing = Arc::downgrade(&documents);
    styles.set_caller(move |_, _, _, _| {
        let documents = typing.upgrade().expect("documents");
        let version = documents.manager().snapshot(id).expect("open").version;
        documents
            .replace_text(id, version, "new  \nlast one  ")
            .expect("edit");
        ALL().map_err(Error::new)
    });
    documents.set_styles(styles);
    documents.save(id).expect("save");
    let text = std::fs::read_to_string(&file).expect("read");
    assert_eq!(text, "new\r\nlast one\r\n");
}

#[test]
fn a_document_typed_in_since_it_was_left_waits() {
    let text = saved(ALL(), "old", |documents, id| {
        let left = documents.manager().snapshot(id).expect("open").version;
        typed(documents, id);
        documents
            .save_left("project-1", Some(&[id]), false, &[(id, left)])
            .expect("save");
        assert!(documents.manager().snapshot(id).expect("open").dirty);
    });
    assert_eq!(text, "old");
}
