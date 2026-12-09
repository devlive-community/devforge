use serde_json::json;

use super::{Kind, MARKER, Split, Splitter, Status, TestTree};

#[test]
fn event_lines_leave_the_output() {
    let mut splitter = Splitter::default();
    let first = splitter.push(&format!(
        "hello\nabc{MARKER}{{\"event\":\"started\"}}\ndef\n##not"
    ));
    assert_eq!(
        first,
        Split {
            text: "hello\nabcdef\n".into(),
            events: vec!["{\"event\":\"started\"}".into()],
        }
    );
    let second = splitter.push(" an event\npartial");
    assert_eq!(second.text, "##not an event\npartial");
    let third = splitter.push(&MARKER[..5]);
    assert_eq!(third.text, "", "may be the start of the marker");
    let fourth = splitter.push(&format!("{}{{}}\r\n", &MARKER[5..]));
    assert_eq!(fourth.events, ["{}"]);
    splitter.push("tail #");
    assert_eq!(splitter.finish().text, "tail #");
}

#[test]
fn events_build_the_tree() {
    let mut tree = TestTree::default();
    let started = |id: &str, parent: Option<&str>, kind: &str| {
        json!({ "event": "started", "id": id, "parent": parent, "name": id, "kind": kind,
            "location": { "class": "a.BTest" } })
        .to_string()
    };
    assert_eq!(
        tree.apply(&started("suite", None, "suite"))
            .expect("node")
            .kind,
        Kind::Suite
    );
    tree.apply(&started("ok", Some("suite"), "test"));
    tree.apply(&started("bad", Some("suite"), "test"));
    tree.apply(&started("hung", Some("suite"), "test"));
    let ok = tree
        .apply(r#"{"event":"finished","id":"ok","status":"passed","millis":3}"#)
        .expect("ok");
    assert_eq!((ok.status, ok.millis), (Status::Passed, Some(3)));
    let bad = tree
        .apply(r#"{"event":"finished","id":"bad","status":"failed","message":"m","expected":"1","actual":"2","trace":"t"}"#)
        .expect("bad");
    assert_eq!(bad.status, Status::Failed);
    assert_eq!(bad.expected.as_deref(), Some("1"));
    assert_eq!(bad.location, Some(json!({ "class": "a.BTest" })));
    assert!(
        tree.apply(r#"{"event":"finished","id":"nobody","status":"passed"}"#)
            .is_none()
    );
    assert!(tree.apply("not json").is_none());
    assert!(tree.apply(r#"{"event":"other"}"#).is_none());

    let aborted = tree.abort_running();
    let ids: Vec<&str> = aborted.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["suite", "hung"]);
    let order: Vec<&str> = tree.nodes().iter().map(|n| n.id.as_str()).collect();
    assert_eq!(order, ["suite", "ok", "bad", "hung"]);
    assert_eq!(tree.nodes()[1].parent.as_deref(), Some("suite"));
}
