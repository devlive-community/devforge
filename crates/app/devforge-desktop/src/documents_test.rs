use std::sync::Arc;
use std::time::Duration;

use devforge_core::EditOrigin;
use devforge_protocol::{Endpoint, Frame, Message, decode, in_proc_pair};

use super::{CHANGED, Change, ChangedParams, Documents, SAVED};

struct Fixture {
    _dir: tempfile::TempDir,
    file: std::path::PathBuf,
    documents: Arc<Documents>,
    page: Endpoint,
}

fn fixture(text: &str) -> Fixture {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("Main.java");
    std::fs::write(&file, text).expect("write");
    let documents = Arc::new(Documents::new().expect("documents"));
    let (page, core) = in_proc_pair();
    documents.listen(core);
    Fixture {
        _dir: dir,
        file,
        documents,
        page,
    }
}

fn change(from: usize, to: usize, insert: &str) -> Change {
    Change {
        from,
        to,
        insert: insert.into(),
    }
}

fn next(page: &Endpoint) -> (String, serde_json::Value) {
    let frame = page
        .recv_frame(Some(Duration::from_secs(5)))
        .expect("receive")
        .expect("frame");
    let Frame::Text(text) = frame else {
        panic!("expected text");
    };
    match decode(&text).expect("decode") {
        Message::Notification { method, params } => (method, params),
        other => panic!("expected a notification, got {other:?}"),
    }
}

fn next_change(page: &Endpoint) -> ChangedParams {
    let (method, params) = next(page);
    assert_eq!(method, CHANGED);
    serde_json::from_value(params).expect("change")
}

#[test]
fn edits_in_utf16_reach_every_session_with_their_source() {
    let f = fixture("héllo 😀 world");
    let opened = f.documents.open("project-1", &f.file).expect("open");
    assert_eq!(opened.name, "Main.java");
    assert_eq!(opened.version, 0);
    assert!(!opened.dirty);

    // Replace "world" (UTF-16 offsets 9..14: the emoji counts twice) with "rope".
    let version = f
        .documents
        .edit(
            "project-1",
            opened.id,
            0,
            &[change(9, 14, "rope")],
            Some("input"),
        )
        .expect("edit");
    assert_eq!(version, 1);
    assert_eq!(
        f.documents.get(opened.id).expect("get").text,
        "héllo 😀 rope"
    );

    let pushed = next_change(&f.page);
    assert_eq!(pushed.version, 1);
    assert_eq!(pushed.changes, vec![change(9, 14, "rope")]);
    assert_eq!(pushed.source.as_deref(), Some("project-1"));
    assert_eq!(pushed.origin, EditOrigin::User);
    assert!(pushed.dirty);
}

#[test]
fn stale_versions_and_bad_offsets_are_refused() {
    let f = fixture("a😀b");
    let opened = f.documents.open("project-1", &f.file).expect("open");
    f.documents
        .edit("project-1", opened.id, 0, &[change(0, 0, "x")], None)
        .expect("edit");
    let stale = f
        .documents
        .edit("project-1", opened.id, 0, &[change(0, 0, "y")], None)
        .expect_err("stale");
    assert_eq!(stale.code(), "document.version-conflict");
    let split = f
        .documents
        .edit("project-1", opened.id, 1, &[change(3, 3, "y")], None)
        .expect_err("inside the emoji");
    assert_eq!(split.code(), "text.utf16.inside-surrogate-pair");
    let backwards = f
        .documents
        .edit("project-1", opened.id, 1, &[change(2, 1, "")], None)
        .expect_err("backwards");
    assert_eq!(backwards.code(), "document.change.invalid");
}

#[test]
fn undo_comes_from_the_core_and_saving_is_announced() {
    let f = fixture("one");
    let opened = f.documents.open("project-1", &f.file).expect("open");
    f.documents
        .edit("project-1", opened.id, 0, &[change(3, 3, " two")], None)
        .expect("edit");
    let _typed = next_change(&f.page);

    f.documents.undo(opened.id).expect("undo");
    let undone = next_change(&f.page);
    assert_eq!(undone.version, 2);
    assert_eq!(undone.origin, EditOrigin::Undo);
    assert_eq!(undone.source, None);
    assert_eq!(undone.changes, vec![change(3, 7, "")]);

    f.documents.redo(opened.id).expect("redo");
    let _redone = next_change(&f.page);
    assert_eq!(f.documents.save_all().expect("save all"), 1);
    let (method, params) = next(&f.page);
    assert_eq!(method, SAVED);
    assert_eq!(params["version"], 3);
    assert_eq!(std::fs::read_to_string(&f.file).expect("read"), "one two");
    assert!(!f.documents.get(opened.id).expect("get").dirty);
}

#[test]
fn undo_and_redo_past_the_history_do_nothing() {
    let f = fixture("one");
    let opened = f.documents.open("project-1", &f.file).expect("open");
    f.documents.undo(opened.id).expect("undo with no history");
    f.documents.redo(opened.id).expect("redo with no history");
    f.documents
        .edit("project-1", opened.id, 0, &[change(3, 3, " two")], None)
        .expect("edit");
    let _typed = next_change(&f.page);
    f.documents.undo(opened.id).expect("undo");
    let _undone = next_change(&f.page);
    f.documents.undo(opened.id).expect("second undo");
    assert_eq!(f.documents.get(opened.id).expect("get").version, 2);
}

#[test]
fn a_document_lives_while_any_window_has_it_open() {
    let f = fixture("text");
    let first = f.documents.open("project-1", &f.file).expect("first");
    let second = f.documents.open("project-2", &f.file).expect("second");
    assert_eq!(first.id, second.id);

    f.documents.window_closed("project-1");
    assert!(f.documents.get(first.id).is_ok(), "still open in project-2");
    f.documents.close("project-2", first.id).expect("close");
    assert_eq!(
        f.documents.get(first.id).expect_err("gone").code(),
        "document.unknown"
    );
    // Closing what a window does not have open is harmless.
    f.documents.close("project-2", first.id).expect("again");
}

#[test]
fn a_file_a_plugin_serves_opens_read_only_and_class_files_open_as_it() {
    use crate::file_systems::{FileSystems, file_system};

    let f = fixture("class A {}");
    let class = f.file.with_file_name("A.class");
    std::fs::write(&class, [0xCA, 0xFE]).expect("write");
    let systems = Arc::new(FileSystems::new(Arc::clone(f.documents.vfs())));
    let plugin = devforge_base::PluginId::parse("com.example.decompiler").expect("id");
    systems
        .add(
            file_system(
                &plugin,
                &serde_json::json!({ "scheme": "decompiled", "impl": "d", "opens": ["*.class"], "extension": "java" }),
            )
            .expect("def"),
        )
        .expect("add");
    systems.set_caller(|_plugin, _implementation, _method, args, _timeout| {
        Ok(serde_json::json!({ "text": format!("// {}", args["path"].as_str().unwrap_or_default()) }))
    });
    let redirects = Arc::clone(&systems);
    f.documents
        .set_redirect(move |path| redirects.opened_as(path));

    let opened = f
        .documents
        .open_requested("w", &class.display().to_string())
        .expect("open");
    // The class's own path inside, as the IDE writes paths: `/C:/...` on Windows.
    let source = devforge_vfs::VfsPath::from_local(&class.with_extension("java")).expect("path");
    let expected = format!("decompiled:///file{}", source.path());
    assert_eq!(opened.path, expected);
    assert_eq!(opened.name, "A.java");
    assert_eq!(opened.text, format!("// {expected}"));
    assert!(opened.readonly);
    let refused = f
        .documents
        .edit("w", opened.id, opened.version, &[change(0, 0, "x")], None)
        .expect_err("read-only");
    assert_eq!(refused.code(), "document.read-only");

    let again = f
        .documents
        .open_requested("w", &expected)
        .expect("by its path");
    assert_eq!(again.id, opened.id, "its own path opens the same document");
    let source = f
        .documents
        .open_requested("w", &f.file.display().to_string())
        .expect("source");
    assert!(!source.readonly);
}

#[test]
fn open_files_changed_on_disk_show_what_is_there_unless_unsaved() {
    let f = fixture("one");
    let opened = f.documents.open("project-1", &f.file).expect("open");
    let path = devforge_vfs::VfsPath::from_local(&f.file).expect("path");
    let changes = devforge_vfs::VfsChangeSet {
        modified: vec![path],
        ..devforge_vfs::VfsChangeSet::default()
    };
    // Unchanged on disk: nothing happens.
    f.documents.files_changed(&changes);
    assert_eq!(f.documents.get(opened.id).expect("get").version, 0);

    std::fs::write(&f.file, "two").expect("write");
    f.documents.files_changed(&changes);
    let reloaded = f.documents.get(opened.id).expect("get");
    assert_eq!(reloaded.text, "two");
    assert!(!reloaded.dirty);
    let pushed = next_change(&f.page);
    assert_eq!(pushed.version, reloaded.version);
    assert!(!pushed.dirty, "the windows hear it has no unsaved changes");

    // Unsaved changes are kept.
    f.documents
        .edit(
            "project-1",
            opened.id,
            reloaded.version,
            &[change(0, 0, "x")],
            Some("input"),
        )
        .expect("edit");
    let _ = next_change(&f.page);
    std::fs::write(&f.file, "three").expect("write");
    f.documents.files_changed(&changes);
    assert_eq!(f.documents.get(opened.id).expect("get").text, "xtwo");
}

#[test]
fn a_borrowed_file_leaves_kept_changes_for_the_editor() {
    let f = fixture("on disk");
    let discarded = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = Arc::clone(&discarded);
    f.documents
        .set_restorer(|_, _| Some("not saved yet".into()));
    f.documents.on_discarded(move |_, _| {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    let borrowed = f.documents.borrow_file(&f.file).expect("borrowed");
    assert_eq!(borrowed.text.to_string(), "on disk");
    assert!(f.documents.open_documents().is_empty(), "no window has it");
    // An editor that opens it meanwhile gets the kept changes, and keeps the file.
    let shown = f.documents.open("main", &f.file).expect("open");
    assert_eq!(shown.text, "not saved yet");
    f.documents.give_back(borrowed.id).expect("given back");
    assert_eq!(
        f.documents.text_of(&f.file).as_deref(),
        Some("not saved yet")
    );
    assert_eq!(discarded.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn what_is_saved_unasked_loses_nothing_on_disk() {
    let f = fixture("one");
    let opened = f.documents.open("project-1", &f.file).expect("open");
    let edit = |version, text: &str| {
        f.documents
            .edit("project-1", opened.id, version, &[change(0, 0, text)], None)
            .expect("edit")
    };
    let read = || std::fs::read_to_string(&f.file).expect("read");
    edit(0, "a ");
    // Another window's documents, and those not named, are not touched.
    f.documents
        .save_unasked("project-2", None, false)
        .expect("save");
    f.documents
        .save_unasked("project-1", Some(&[]), false)
        .expect("save");
    assert_eq!(read(), "one");
    let changed = f
        .documents
        .save_unasked("project-1", None, false)
        .expect("save");
    assert!(changed.is_empty());
    assert_eq!(read(), "a one");

    // Something else wrote the file meanwhile.
    edit(1, "b ");
    std::fs::write(&f.file, "theirs").expect("write");
    let changed = f
        .documents
        .save_unasked("project-1", Some(&[opened.id]), false)
        .expect("save");
    assert_eq!(changed.len(), 1);
    assert_eq!(read(), "theirs");
    // The user's own save writes it, and it is saved as before from then on.
    f.documents.save(opened.id).expect("save");
    edit(2, "c ");
    f.documents
        .save_unasked("project-1", None, false)
        .expect("save");
    assert_eq!(read(), "c b a one");

    // A file that is gone is not made again.
    edit(3, "d ");
    std::fs::remove_file(&f.file).expect("remove");
    f.documents
        .save_unasked("project-1", None, false)
        .expect("save");
    assert!(!f.file.exists());
}

#[test]
fn text_kept_from_an_earlier_run_is_saved_only_by_the_user() {
    let f = fixture("one");
    f.documents.set_restorer(|_, _| Some("kept".into()));
    let opened = f.documents.open("project-1", &f.file).expect("open");
    assert!(opened.dirty);
    f.documents
        .save_unasked("project-1", None, false)
        .expect("save");
    assert_eq!(std::fs::read_to_string(&f.file).expect("read"), "one");
}
