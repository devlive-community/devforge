use serde_json::json;

use super::*;
use crate::testing::MemoryFiles;

fn rename_set() -> ChangeSet {
    let mut set: ChangeSet = serde_json::from_value(json!({ "changes": [
        { "path": "/Foo.java", "kind": "edit", "edits": [{ "start": 6, "end": 9, "old": "Foo", "text": "Bar" }] },
        { "path": "/Use.java", "kind": "edit", "edits": [{ "start": 0, "end": 3, "old": "Foo", "text": "Bar" }] },
        { "path": "/Foo.java", "kind": "move", "to": "/Bar.java" },
        { "path": "/package-info.java", "kind": "create", "text": "package p;" },
        { "path": "/Old.java", "kind": "delete" }
    ] }))
    .expect("set");
    set.name_changes();
    set
}

fn start() -> MemoryFiles {
    MemoryFiles::with(&[
        ("/Foo.java", "class Foo {}"),
        ("/Use.java", "Foo f;"),
        ("/Old.java", "old"),
    ])
}

#[test]
fn change_sets_apply_as_one_and_come_back() {
    let mut files = start();
    let undo = apply(&rename_set(), &mut files).expect("apply");
    let expected = MemoryFiles::with(&[
        ("/Bar.java", "class Bar {}"),
        ("/Use.java", "Bar f;"),
        ("/package-info.java", "package p;"),
    ]);
    assert_eq!(files.files, expected.files);
    assert_eq!(undo.files().len(), 5);

    undo.undo(&mut files).expect("undo");
    assert_eq!(files.files, start().files);
}

#[test]
fn a_failing_change_takes_back_the_ones_before_it() {
    let mut files = start();
    files.failing = Some("/Old.java".into());
    let error = apply(&rename_set(), &mut files).expect_err("fails");
    assert_eq!(error.code(), "test.failed");
    files.failing = None;
    assert_eq!(files.files, start().files);
}

#[test]
fn conflicts_stop_it_before_anything_is_done() {
    let mut files = start();
    files.files.insert("/Use.java".into(), "Baz f;".into());
    let before = files.files.clone();
    let error = apply(&rename_set(), &mut files).expect_err("stale");
    assert_eq!(error.code(), "refactor.conflicts");
    assert_eq!(files.files, before);

    let mut language: ChangeSet = rename_set();
    language.conflicts.push(Conflict {
        severity: Severity::Warning,
        key: "w".into(),
        params: Default::default(),
        path: None,
        start: None,
        end: None,
    });
    assert!(
        apply(&language, &mut start()).is_ok(),
        "warnings do not stop it"
    );
    language.conflicts[0].severity = Severity::Error;
    assert_eq!(
        apply(&language, &mut start()).expect_err("error").code(),
        "refactor.conflicts"
    );
}

#[test]
fn undo_leaves_files_changed_since_alone() {
    let mut files = start();
    let undo = apply(&rename_set(), &mut files).expect("apply");
    files
        .files
        .insert("/Use.java".into(), "Bar f; // edited".into());
    let after = files.files.clone();
    assert_eq!(
        undo.undo(&mut files).expect_err("stale").code(),
        "refactor.undo-stale"
    );
    assert_eq!(files.files, after);
}

#[test]
fn undos_join_and_tell_each_files_net_change() {
    let mut files = start();
    let first = apply(&rename_set(), &mut files).expect("first");
    let second: ChangeSet = serde_json::from_value(json!({ "changes": [
        { "path": "/Bar.java", "kind": "edit", "edits": [{ "start": 0, "end": 5, "old": "class", "text": "final class" }] },
        { "path": "/package-info.java", "kind": "delete" },
        { "path": "/New.java", "kind": "create", "text": "new" }
    ] }))
    .expect("set");
    let second = apply(&second, &mut files).expect("second");
    let both = Undo::joined([&first, &second]);
    let stored: Undo =
        serde_json::from_value(serde_json::to_value(&both).expect("json")).expect("back");
    assert_eq!(stored, both);
    let net: Vec<(String, String, Before)> = both
        .net()
        .into_iter()
        .map(|c| {
            (
                c.path.display().to_string(),
                c.original.display().to_string(),
                c.before,
            )
        })
        .collect();
    let text = |t: &str| Before::Text { text: t.into() };
    assert_eq!(
        net,
        [
            ("/Bar.java".into(), "/Foo.java".into(), text("class Foo {}")),
            ("/Use.java".into(), "/Use.java".into(), text("Foo f;")),
            ("/Old.java".into(), "/Old.java".into(), text("old")),
            ("/New.java".into(), "/New.java".into(), Before::Missing),
        ]
    );
    both.undo(&mut files).expect("undo");
    assert_eq!(files.files, start().files);
    assert!(Undo::default().is_empty());
}
