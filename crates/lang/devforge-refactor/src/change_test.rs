use std::collections::BTreeSet;
use std::path::Path;

use serde_json::json;

use super::*;

fn set(value: serde_json::Value) -> ChangeSet {
    let mut set: ChangeSet = serde_json::from_value(value).expect("change set");
    set.name_changes();
    set
}

fn keys(set: &ChangeSet, files: &[(&str, &str)]) -> Vec<(String, String)> {
    let files: Vec<(String, String)> = files
        .iter()
        .map(|(p, t)| ((*p).to_string(), (*t).to_string()))
        .collect();
    let text = move |path: &Path| {
        files
            .iter()
            .find(|(p, _)| Path::new(p) == path)
            .map(|(_, t)| t.clone())
    };
    check(set, &text, &|path| text(path).is_some())
        .into_iter()
        .map(|c| {
            (
                c.key,
                c.path.map(|p| p.display().to_string()).unwrap_or_default(),
            )
        })
        .collect()
}

#[test]
fn change_sets_read_from_json_and_name_their_parts() {
    let read = set(json!({
        "title": "refactor.rename",
        "changes": [
            { "path": "/a.java", "kind": "edit", "edits": [{ "start": 0, "end": 3, "old": "Foo", "text": "Bar" }, { "start": 9, "end": 12, "text": "Bar", "category": "comment" }] },
            { "id": "mine", "path": "/b.java", "kind": "move", "to": "/c.java" },
            { "path": "/d.java", "kind": "create", "text": "x" },
            { "path": "/e.java", "kind": "delete" }
        ]
    }));
    assert_eq!(read.changes[0].id, "c0");
    let Operation::Edit { edits } = &read.changes[0].operation else {
        panic!("edit")
    };
    assert_eq!(
        (
            edits[0].id.as_str(),
            edits[1].id.as_str(),
            edits[1].category
        ),
        ("c0e0", "c0e1", Category::Comment)
    );
    assert_eq!(read.changes[1].id, "mine");
    assert_eq!(
        read.changes[1].operation,
        Operation::Move {
            to: "/c.java".into()
        }
    );

    let kept = read.without(&BTreeSet::from(["c0e1".to_string(), "c2".to_string()]));
    assert_eq!(kept.changes.len(), 3);
    let Operation::Edit { edits } = &kept.changes[0].operation else {
        panic!("edit")
    };
    assert_eq!(edits.len(), 1);
    let emptied = read.without(&BTreeSet::from(["c0e0".to_string(), "c0e1".to_string()]));
    assert_eq!(emptied.changes[0].id, "mine");
}

#[test]
fn what_any_change_set_can_get_wrong_is_found() {
    let files = [("/a", "class Foo {}"), ("/b", "b"), ("/taken", "t")];
    let good = set(json!({ "changes": [
        { "path": "/a", "kind": "edit", "edits": [{ "start": 6, "end": 9, "old": "Foo", "text": "Bar" }, { "start": 0, "end": 0, "text": "// x\n" }] },
        { "path": "/b", "kind": "move", "to": "/c" },
        { "path": "/new", "kind": "create", "text": "" }
    ] }));
    assert_eq!(keys(&good, &files), []);

    let bad = set(json!({ "changes": [
        { "path": "/a", "kind": "edit", "edits": [{ "start": 6, "end": 9, "old": "Baz", "text": "Bar" }] },
        { "path": "/missing", "kind": "edit", "edits": [] },
        { "path": "/b", "kind": "move", "to": "/taken" },
        { "path": "/taken", "kind": "create", "text": "" },
        { "path": "/b", "kind": "edit", "edits": [{ "start": 0, "end": 1, "text": "x" }, { "start": 0, "end": 1, "text": "y" }] },
        { "path": "/b", "kind": "delete" }
    ] }));
    let found = keys(&bad, &files);
    let expected: Vec<(String, String)> = [
        ("refactor.stale", "/a"),
        ("refactor.file-missing", "/missing"),
        ("refactor.exists", "/taken"),
        ("refactor.exists", "/taken"),
        ("refactor.overlapping", "/b"),
        ("refactor.edited-deleted", "/b"),
    ]
    .iter()
    .map(|(k, p)| ((*k).to_string(), (*p).to_string()))
    .collect();
    assert_eq!(found, expected);

    let outside = set(
        json!({ "changes": [{ "path": "/b", "kind": "edit", "edits": [{ "start": 0, "end": 5, "text": "" }] }] }),
    );
    assert_eq!(
        keys(&outside, &files),
        [("refactor.overlapping".to_string(), "/b".to_string())]
    );
}

#[test]
fn edits_apply_in_order_of_place() {
    let edits = vec![
        TextChange {
            id: String::new(),
            start: 6,
            end: 9,
            old: None,
            text: "Bar".into(),
            category: Category::Code,
        },
        TextChange {
            id: String::new(),
            start: 0,
            end: 0,
            old: None,
            text: "// x\n".into(),
            category: Category::Code,
        },
    ];
    assert_eq!(edited("class Foo {}", &edits), "// x\nclass Bar {}");
}
