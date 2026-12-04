use std::sync::{Arc, Mutex};

use devforge_base::{Error, Result};

use super::{UndoManager, UndoableAction};

type Docs = Arc<Mutex<std::collections::HashMap<String, String>>>;

/// Appends text to a document.
struct Append {
    docs: Docs,
    doc: String,
    text: String,
}

impl UndoableAction for Append {
    fn undo(&self) -> Result<()> {
        let mut docs = self.docs.lock().expect("lock");
        let content = docs.entry(self.doc.clone()).or_default();
        let len = content.len() - self.text.len();
        content.truncate(len);
        Ok(())
    }

    fn redo(&self) -> Result<()> {
        self.docs
            .lock()
            .expect("lock")
            .entry(self.doc.clone())
            .or_default()
            .push_str(&self.text);
        Ok(())
    }
}

fn apply(manager: &UndoManager, docs: &Docs, doc: &str, text: &str, merge: Option<&str>) {
    let action = Arc::new(Append {
        docs: Arc::clone(docs),
        doc: doc.into(),
        text: text.into(),
    });
    action.redo().expect("apply");
    manager.record(doc, merge, action);
}

fn content(docs: &Docs, doc: &str) -> String {
    docs.lock()
        .expect("lock")
        .get(doc)
        .cloned()
        .unwrap_or_default()
}

#[test]
fn merges_typing_and_undoes_and_redoes() {
    let manager = UndoManager::new();
    let docs = Docs::default();
    for ch in ["a", "b", "c"] {
        apply(&manager, &docs, "A.java", ch, Some("typing"));
    }
    apply(&manager, &docs, "A.java", "!", None);

    manager.undo("A.java").expect("undo !");
    assert_eq!(content(&docs, "A.java"), "abc");
    manager.undo("A.java").expect("undo typing");
    assert_eq!(content(&docs, "A.java"), "");
    assert_eq!(
        manager.undo("A.java").expect_err("empty").code(),
        "undo.nothing-to-undo"
    );
    manager.redo("A.java").expect("redo");
    assert_eq!(content(&docs, "A.java"), "abc");

    apply(&manager, &docs, "A.java", "x", Some("typing"));
    assert!(!manager.can_redo("A.java"), "new edits clear redo");
    manager.undo("A.java").expect("undo x");
    assert_eq!(
        content(&docs, "A.java"),
        "abc",
        "redone typing run did not absorb x"
    );
}

#[test]
fn global_groups_span_documents_and_block_out_of_order_undo() {
    let manager = UndoManager::new();
    let docs = Docs::default();
    manager.begin_group("Rename");
    apply(&manager, &docs, "A.java", "1", None);
    manager.begin_group("nested");
    apply(&manager, &docs, "B.java", "1", None);
    manager.end_group();
    assert_eq!(
        manager.undo("A.java").expect_err("open").code(),
        "undo.group-open"
    );
    manager.end_group();
    assert_eq!(manager.undo_name("B.java").as_deref(), Some("Rename"));

    apply(&manager, &docs, "B.java", "2", None);
    let error = manager.undo("A.java").expect_err("blocked");
    assert_eq!(error.code(), "undo.blocked");

    manager.undo("B.java").expect("undo local");
    manager.undo("A.java").expect("undo global");
    assert_eq!(content(&docs, "A.java"), "");
    assert_eq!(content(&docs, "B.java"), "");
    manager
        .redo("B.java")
        .expect("redo global from the other side");
    assert_eq!(content(&docs, "A.java"), "1");
}

struct Failing;
impl UndoableAction for Failing {
    fn undo(&self) -> Result<()> {
        Err(Error::new("test.broken"))
    }
    fn redo(&self) -> Result<()> {
        Ok(())
    }
}

#[test]
fn a_failed_undo_drops_the_documents_history() {
    let manager = UndoManager::with_depth(2);
    let docs = Docs::default();
    apply(&manager, &docs, "A.java", "1", None);
    manager.record("A.java", None, Arc::new(Failing));
    assert_eq!(
        manager.undo("A.java").expect_err("fails").code(),
        "undo.failed"
    );
    assert!(!manager.can_undo("A.java"));
}

#[test]
fn limits_history_depth() {
    let manager = UndoManager::with_depth(2);
    let docs = Docs::default();
    for text in ["1", "2", "3"] {
        apply(&manager, &docs, "A.java", text, None);
    }
    manager.undo("A.java").expect("undo 3");
    manager.undo("A.java").expect("undo 2");
    assert!(!manager.can_undo("A.java"));
    assert_eq!(content(&docs, "A.java"), "1");
}
