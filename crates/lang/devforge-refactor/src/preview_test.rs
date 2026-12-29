use std::path::Path;

use serde_json::json;

use super::*;

#[test]
fn previews_show_each_edit_s_line_and_the_whole_texts() {
    let mut set: ChangeSet = serde_json::from_value(json!({ "changes": [
        { "path": "/a", "kind": "edit", "edits": [
            { "start": 16, "end": 19, "text": "Bar" },
            { "start": 6, "end": 9, "text": "Bar", "category": "comment" }
        ] },
        { "path": "/b", "kind": "move", "to": "/c" },
        { "path": "/n", "kind": "create", "text": "new" },
        { "path": "/gone", "kind": "delete" }
    ], "conflicts": [{ "severity": "warning", "key": "java.rename.hides", "params": { "name": "Bar" } }] }))
    .expect("set");
    set.name_changes();
    let text = |path: &Path| match path.to_str() {
        Some("/a") => Some("// é Foo\nclass Foo {}".to_string()),
        Some("/b") => Some("b".to_string()),
        Some("/gone") => Some("old".to_string()),
        _ => None,
    };
    let shown = preview(&set, &text, &|path| text(path).is_some());
    assert_eq!(shown.conflicts.len(), 1);
    let a = &shown.files[0];
    assert_eq!(a.after.as_deref(), Some("// é Bar\nclass Bar {}"));
    assert_eq!(a.edits.len(), 2);
    let first = &a.edits[0];
    assert_eq!(
        (first.id.as_str(), first.line, first.category),
        ("c0e1", 0, Category::Comment)
    );
    assert_eq!(
        (first.before.as_str(), first.after.as_str()),
        ("// é Foo", "// é Bar")
    );
    assert_eq!((first.removed, first.added), ((5, 8), (5, 8)));
    assert_eq!(
        (a.edits[1].line, a.edits[1].before.as_str()),
        (1, "class Foo {}")
    );
    assert_eq!(
        (shown.files[1].kind, shown.files[1].to.as_deref()),
        ("move", Some(Path::new("/c")))
    );
    assert_eq!(
        (
            shown.files[2].before.clone(),
            shown.files[2].after.as_deref()
        ),
        (None, Some("new"))
    );
    assert_eq!(
        (
            shown.files[3].before.as_deref(),
            shown.files[3].after.clone()
        ),
        (Some("old"), None)
    );
}

#[test]
fn a_stale_file_shows_its_conflict_and_no_edits() {
    let mut set: ChangeSet = serde_json::from_value(json!({ "changes": [
        { "path": "/a", "kind": "edit", "edits": [{ "start": 0, "end": 3, "old": "Foo", "text": "Bar" }] }
    ] }))
    .expect("set");
    set.name_changes();
    let shown = preview(&set, &|_| Some("Baz".to_string()), &|_| true);
    assert_eq!(shown.conflicts[0].key, "refactor.stale");
    assert!(shown.files[0].edits.is_empty());
    assert_eq!(shown.files[0].after.as_deref(), Some("Baz"));
}
