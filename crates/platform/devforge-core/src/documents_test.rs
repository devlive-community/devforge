use std::sync::{Arc, Mutex};

use devforge_ext::{MessageBus, Scope};
use devforge_text::{TextEdit, TextRange, TextSize};
use devforge_vfs::{Vfs, VfsPath};

use super::{DOCUMENT_CHANGED, DocumentManager, EditOrigin};

fn edit(start: u32, end: u32, text: &str) -> TextEdit {
    TextEdit::replace(
        TextRange::new(TextSize::new(start), TextSize::new(end)),
        text,
    )
}

struct Fixture {
    _dir: tempfile::TempDir,
    file: std::path::PathBuf,
    path: VfsPath,
    manager: Arc<DocumentManager>,
    origins: Arc<Mutex<Vec<(u64, EditOrigin)>>>,
    _scope: Arc<Scope>,
}

fn fixture(content: &[u8]) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("Main.java");
    std::fs::write(&file, content).expect("write");
    let bus = MessageBus::new("app");
    let scope = Scope::root("test");
    let origins = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&origins);
    bus.subscribe(&DOCUMENT_CHANGED, &scope, move |change| {
        sink.lock()
            .expect("lock")
            .push((change.version, change.origin));
    })
    .expect("subscribe");
    Fixture {
        path: VfsPath::from_local(&file).expect("absolute"),
        file,
        _dir: dir,
        manager: DocumentManager::new(Arc::new(Vfs::new()), bus),
        origins,
        _scope: scope,
    }
}

#[test]
fn edits_are_versioned_published_and_saved_in_the_original_format() {
    let f = fixture(b"class A {\r\n}\r\n");
    let doc = f.manager.open(&f.path, "utf-8").expect("open");
    assert_eq!(doc.text.to_string(), "class A {\n}\n");

    let v1 = f
        .manager
        .edit(
            doc.id,
            Some(0),
            vec![edit(6, 7, "Main")],
            EditOrigin::User,
            None,
        )
        .expect("edit");
    assert_eq!(v1, 1);
    let conflict = f
        .manager
        .edit(
            doc.id,
            Some(0),
            vec![edit(0, 0, "x")],
            EditOrigin::User,
            None,
        )
        .expect_err("stale");
    assert_eq!(conflict.code(), "document.version-conflict");

    assert_eq!(f.manager.dirty_documents(), [doc.id]);
    f.manager.save(doc.id).expect("save");
    assert!(f.manager.dirty_documents().is_empty());
    assert_eq!(
        std::fs::read(&f.file).expect("read"),
        b"class Main {\r\n}\r\n"
    );
    assert_eq!(*f.origins.lock().expect("lock"), [(1, EditOrigin::User)]);
}

#[test]
fn undo_and_redo_restore_multi_edit_changes() {
    let f = fixture(b"int a = 1;\nint b = 2;\n");
    let doc = f.manager.open(&f.path, "utf-8").expect("open");
    // Two edits in one change, with different length deltas.
    f.manager
        .edit(
            doc.id,
            Some(0),
            vec![edit(15, 16, "beta"), edit(4, 5, "alpha")],
            EditOrigin::User,
            None,
        )
        .expect("edit");
    let text = |m: &DocumentManager| m.snapshot(doc.id).expect("open").text.to_string();
    assert_eq!(text(&f.manager), "int alpha = 1;\nint beta = 2;\n");

    f.manager.undo(doc.id).expect("undo");
    assert_eq!(text(&f.manager), "int a = 1;\nint b = 2;\n");
    f.manager.redo(doc.id).expect("redo");
    assert_eq!(text(&f.manager), "int alpha = 1;\nint beta = 2;\n");

    let origins: Vec<_> = f
        .origins
        .lock()
        .expect("lock")
        .iter()
        .map(|(_, o)| *o)
        .collect();
    assert_eq!(
        origins,
        [EditOrigin::User, EditOrigin::Undo, EditOrigin::Redo]
    );
    assert_eq!(f.manager.snapshot(doc.id).expect("open").version, 3);
}

#[test]
fn reload_respects_unsaved_changes() {
    let f = fixture(b"one\n");
    let doc = f.manager.open(&f.path, "utf-8").expect("open");
    f.manager
        .edit(
            doc.id,
            None,
            vec![edit(0, 3, "uno")],
            EditOrigin::User,
            None,
        )
        .expect("edit");
    std::fs::write(&f.file, b"two\n").expect("external change");

    assert_eq!(
        f.manager
            .reload(doc.id, false, "utf-8")
            .expect_err("dirty")
            .code(),
        "document.dirty"
    );
    f.manager.reload(doc.id, true, "utf-8").expect("forced");
    let snapshot = f.manager.snapshot(doc.id).expect("open");
    assert_eq!(snapshot.text.to_string(), "two\n");
    assert!(!snapshot.dirty);
    assert!(!f.manager.undo_manager().can_undo(&doc.id.to_string()));
}

#[test]
fn shares_open_documents_and_closes_on_last_release() {
    let f = fixture(b"x");
    let first = f.manager.open(&f.path, "utf-8").expect("open");
    let second = f.manager.open(&f.path, "utf-8").expect("open again");
    assert_eq!(first.id, second.id);
    assert!(!f.manager.close(first.id).expect("close one"));
    assert!(f.manager.close(first.id).expect("close last"));
    assert!(f.manager.snapshot(first.id).is_none());
    assert!(f.manager.find(&f.path).is_none());
    assert_eq!(
        f.manager.close(first.id).expect_err("gone").code(),
        "document.unknown"
    );
}

#[test]
fn a_document_follows_its_file_to_another_path() {
    let f = fixture(b"class Main {}");
    let id = f.manager.open(&f.path, "utf-8").expect("open").id;
    let moved = f.file.with_file_name("Moved.java");
    std::fs::rename(&f.file, &moved).expect("rename");
    let to = VfsPath::from_local(&moved).expect("path");
    f.manager.relocate(id, &to).expect("relocate");
    assert_eq!(f.manager.find(&to), Some(id));
    assert_eq!(f.manager.find(&f.path), None);
    assert_eq!(f.manager.snapshot(id).expect("snapshot").path, to);

    std::fs::write(&f.file, "class Other {}").expect("write");
    let other = f.manager.open(&f.path, "utf-8").expect("open other").id;
    assert_eq!(
        f.manager.relocate(other, &to).expect_err("taken").code(),
        "document.exists"
    );
}
