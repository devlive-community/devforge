use std::collections::BTreeSet;
use std::fs;

use serde_json::json;

use super::*;
use crate::documents::Change;

fn change_set(value: serde_json::Value) -> ChangeSet {
    serde_json::from_value(value).expect("change set")
}

struct Fixture {
    _temp: tempfile::TempDir,
    root: std::path::PathBuf,
    documents: Documents,
    refactorings: Refactorings,
}

fn fixture() -> Fixture {
    let temp = tempfile::tempdir().expect("temp");
    let root = devforge_base::path::canonical(temp.path()).expect("canonical");
    fs::write(root.join("Foo.java"), "class Foo {}\n").expect("write");
    fs::write(root.join("Use.java"), "Foo f; // Foo\n").expect("write");
    Fixture {
        _temp: temp,
        root,
        documents: Documents::new().expect("documents"),
        refactorings: Refactorings::default(),
    }
}

#[test]
fn closed_files_keep_how_they_are_stored() {
    let f = fixture();
    let edit = |name: &str, old: &str, text: &str| {
        let set = change_set(
            json!({ "changes": [{ "path": f.root.join(name), "kind": "edit",
            "edits": [{ "start": 0, "end": old.len(), "old": old, "text": text }] }] }),
        );
        f.refactorings.apply(&f.documents, set, &BTreeSet::new())
    };
    let windows = b"\xEF\xBB\xBFone\r\ntwo\r\n";
    fs::write(f.root.join("win.txt"), windows).expect("write");
    edit("win.txt", "one\n", "1\n\u{4e00}\n").expect("apply");
    assert_eq!(
        fs::read(f.root.join("win.txt")).expect("read"),
        "\u{feff}1\r\n\u{4e00}\r\ntwo\r\n".as_bytes()
    );
    f.refactorings.undo(&f.documents).expect("undo");
    assert_eq!(fs::read(f.root.join("win.txt")).expect("read"), windows);
}

/// Renames Foo to Bar in both files and moves Foo.java to Bar.java.
fn rename(root: &Path) -> ChangeSet {
    change_set(json!({ "title": "refactor.rename", "changes": [
        { "path": root.join("Foo.java"), "kind": "edit", "edits": [{ "start": 6, "end": 9, "old": "Foo", "text": "Bar" }] },
        { "path": root.join("Use.java"), "kind": "edit", "edits": [
            { "start": 0, "end": 3, "old": "Foo", "text": "Bar" },
            { "start": 10, "end": 13, "old": "Foo", "text": "Bar", "category": "comment" }
        ] },
        { "path": root.join("Foo.java"), "kind": "move", "to": root.join("Bar.java") }
    ] }))
}

#[test]
fn closed_files_are_written_and_taken_back() {
    let f = fixture();
    let shown = f.refactorings.preview(&f.documents, rename(&f.root));
    assert!(shown.conflicts.is_empty(), "{:?}", shown.conflicts);
    assert_eq!(shown.files[1].edits.len(), 2);

    // The mention in the comment is left out.
    let exclude = BTreeSet::from(["c1e1".to_string()]);
    assert_eq!(
        f.refactorings
            .apply(&f.documents, rename(&f.root), &exclude)
            .expect("apply"),
        3
    );
    assert!(!f.root.join("Foo.java").exists());
    assert_eq!(
        fs::read_to_string(f.root.join("Bar.java")).expect("bar"),
        "class Bar {}\n"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("Use.java")).expect("use"),
        "Bar f; // Foo\n"
    );

    f.refactorings.undo(&f.documents).expect("undo");
    assert_eq!(
        fs::read_to_string(f.root.join("Foo.java")).expect("foo"),
        "class Foo {}\n"
    );
    assert!(!f.root.join("Bar.java").exists());
    assert_eq!(
        fs::read_to_string(f.root.join("Use.java")).expect("use"),
        "Foo f; // Foo\n"
    );
    assert_eq!(
        f.refactorings.undo(&f.documents).expect_err("empty").code(),
        "refactor.nothing-to-undo"
    );
}

#[test]
fn open_files_change_in_their_editor_and_stay_unsaved() {
    let f = fixture();
    let opened = f
        .documents
        .open("project-1", &f.root.join("Use.java"))
        .expect("open");
    let set = change_set(json!({ "changes": [
        { "path": f.root.join("Use.java"), "kind": "edit", "edits": [{ "start": 0, "end": 3, "old": "Foo", "text": "Bar" }] }
    ] }));
    f.refactorings
        .apply(&f.documents, set, &BTreeSet::new())
        .expect("apply");
    assert_eq!(
        f.documents.text_of(&f.root.join("Use.java")).as_deref(),
        Some("Bar f; // Foo\n")
    );
    assert_eq!(
        fs::read_to_string(f.root.join("Use.java")).expect("disk"),
        "Foo f; // Foo\n"
    );
    assert_eq!(
        f.documents
            .open_state(&f.root.join("Use.java"))
            .map(|s| s.2),
        Some(true)
    );
    assert!(f.documents.get(opened.id).expect("get").version > opened.version);

    f.refactorings.undo(&f.documents).expect("undo");
    assert_eq!(
        f.documents.text_of(&f.root.join("Use.java")).as_deref(),
        Some("Foo f; // Foo\n")
    );
}

#[test]
fn unsaved_files_are_not_moved_away_and_stale_edits_are_refused() {
    let f = fixture();
    let opened = f
        .documents
        .open("project-1", &f.root.join("Foo.java"))
        .expect("open");
    let change = Change {
        from: 0,
        to: 0,
        insert: "// note\n".into(),
    };
    f.documents
        .edit("editor-1", opened.id, opened.version, &[change], None)
        .expect("edit");

    let shown = f.refactorings.preview(&f.documents, rename(&f.root));
    let keys: Vec<&str> = shown.conflicts.iter().map(|c| c.key.as_str()).collect();
    // The editor's text moved the class name, so the edit is stale too.
    assert_eq!(keys, ["refactor.stale", "refactor.unsaved"]);
    let error = f
        .refactorings
        .apply(&f.documents, rename(&f.root), &BTreeSet::new())
        .expect_err("refused");
    assert_eq!(error.code(), "refactor.conflicts");
    assert_eq!(
        fs::read_to_string(f.root.join("Use.java")).expect("use"),
        "Foo f; // Foo\n"
    );
}

#[test]
fn an_open_file_moved_keeps_its_edits_and_its_editor_follows() {
    let f = fixture();
    let foo = f.root.join("Foo.java");
    let bar = f.root.join("Bar.java");
    let opened = f.documents.open("project-1", &foo).expect("open");
    f.refactorings
        .apply(&f.documents, rename(&f.root), &BTreeSet::new())
        .expect("apply");
    // Written where it went, and the editor holds it there, saved.
    assert_eq!(fs::read_to_string(&bar).expect("bar"), "class Bar {}\n");
    assert_eq!(f.documents.open_state(&foo), None);
    let (id, _, dirty) = f.documents.open_state(&bar).expect("open at its new path");
    assert_eq!((id, dirty), (opened.id, false));
    assert_eq!(f.documents.text_of(&bar).as_deref(), Some("class Bar {}\n"));

    // Taken back: the editor goes back with it.
    f.refactorings.undo(&f.documents).expect("undo");
    assert_eq!(f.documents.open_state(&bar), None);
    assert_eq!(f.documents.text_of(&foo).as_deref(), Some("class Foo {}\n"));
}
