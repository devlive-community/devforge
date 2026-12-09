use serde_json::json;

use super::{Change, SyncKind, SyncedDocument, sync_kind, wants_saves};

fn change(from: usize, to: usize, insert: &str) -> Change {
    Change {
        from,
        to,
        insert: insert.into(),
    }
}

#[test]
fn servers_say_how_they_follow_documents() {
    assert_eq!(
        sync_kind(&json!({ "textDocumentSync": 2 })),
        SyncKind::Incremental
    );
    assert_eq!(
        sync_kind(&json!({ "textDocumentSync": { "openClose": true, "change": 1 } })),
        SyncKind::Full
    );
    assert_eq!(sync_kind(&json!({})), SyncKind::None);
    assert!(wants_saves(
        &json!({ "textDocumentSync": { "save": { "includeText": false } } })
    ));
    assert!(!wants_saves(&json!({ "textDocumentSync": 2 })));
}

#[test]
fn changes_are_sent_by_range_from_the_last_to_the_first() {
    let mut document =
        SyncedDocument::new("file:///a".into(), "rust".into(), 1, "ab\ncdé\nf".into());
    let params = document
        .change(
            2,
            &[change(0, 1, "X"), change(4, 6, "YY\nZ")],
            SyncKind::Incremental,
        )
        .expect("change")
        .expect("params");
    assert_eq!(document.text(), "Xb\ncYY\nZ\nf");
    assert_eq!(document.version(), 2);
    assert_eq!(
        params,
        json!({
            "textDocument": { "uri": "file:///a", "version": 2 },
            "contentChanges": [
                { "range": { "start": { "line": 1, "character": 1 },
                             "end": { "line": 1, "character": 3 } }, "text": "YY\nZ" },
                { "range": { "start": { "line": 0, "character": 0 },
                             "end": { "line": 0, "character": 1 } }, "text": "X" },
            ],
        })
    );
}

#[test]
fn a_full_change_carries_the_text() {
    let mut document = SyncedDocument::new("file:///a".into(), "go".into(), 1, "😀a".into());
    let params = document
        .change(5, &[change(2, 3, "b")], SyncKind::Full)
        .expect("change")
        .expect("params");
    assert_eq!(params["contentChanges"], json!([{ "text": "😀b" }]));
    assert!(
        document
            .change(6, &[change(1, 1, "x")], SyncKind::Full)
            .is_err()
    );
    assert!(
        document
            .change(6, &[change(9, 9, "x")], SyncKind::Full)
            .is_err()
    );
    assert_eq!(document.change(6, &[], SyncKind::None).expect("none"), None);
    let reset = document
        .reset(7, "new".into(), SyncKind::Incremental)
        .expect("reset");
    assert_eq!(reset["contentChanges"][0]["text"], "new");
    assert_eq!(document.text(), "new");
    assert_eq!(document.open_params()["textDocument"]["version"], 7);
}
