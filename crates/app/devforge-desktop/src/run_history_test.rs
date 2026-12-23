use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use devforge_store::Store;
use serde_json::{Value, json};

use super::{PastCoverage, RunHistory};
use crate::coverage::FileLines;
use crate::test_events::{Node, TestTree};

fn history() -> RunHistory {
    RunHistory::new(Arc::new(Store::in_memory().expect("store"))).expect("history")
}

/// Tests that ended as told.
fn ended(tests: &[(&str, &str)]) -> Vec<Node> {
    let mut tree = TestTree::default();
    for (id, status) in tests {
        let started =
            json!({ "event": "started", "id": id, "name": id, "kind": "test", "location": id });
        let finished = json!({ "event": "finished", "id": id, "status": status, "message": "m" });
        tree.apply(&started.to_string()).expect("started");
        tree.apply(&finished.to_string()).expect("finished");
    }
    tree.nodes().to_vec()
}

fn statuses(run: &Value) -> Vec<(&str, &str)> {
    run.as_array()
        .expect("nodes")
        .iter()
        .map(|n| {
            (
                n["id"].as_str().expect("id"),
                n["status"].as_str().expect("status"),
            )
        })
        .collect()
}

#[test]
fn tests_are_kept_by_configuration_and_project() {
    let history = history();
    let root = Path::new("/p");
    let keep = |name: &str, partial, tests: &[(&str, &str)]| {
        history
            .keep_tests(root, name, partial, &ended(tests))
            .expect("kept");
    };
    keep("All", false, &[("a", "failed"), ("b", "passed")]);
    keep("One", false, &[("c", "passed")]);
    // Only the failed one ran again.
    keep("All", true, &[("a", "passed")]);
    let runs = history.tests(root).expect("runs");
    assert_eq!(runs.len(), 2);
    assert_eq!(statuses(&runs[0]), [("c", "passed")]);
    assert_eq!(statuses(&runs[1]), [("a", "passed"), ("b", "passed")]);
    assert_eq!(runs[1][0]["location"], "a");
    assert_eq!(runs[1][0]["message"], Value::Null);
    // A whole run forgets tests that are no more.
    keep("All", false, &[("a", "passed")]);
    assert_eq!(
        statuses(&history.tests(root).expect("runs")[1]),
        [("a", "passed")]
    );
    assert!(history.tests(Path::new("/q")).expect("none").is_empty());

    for index in 0..60 {
        keep(&format!("t{index}"), false, &[("x", "passed")]);
    }
    assert_eq!(history.tests(root).expect("runs").len(), 50);
}

#[test]
fn a_project_keeps_its_latest_coverage() {
    let history = history();
    let root = Path::new("/p");
    let mut past = PastCoverage {
        name: "Main".into(),
        started: UNIX_EPOCH + Duration::new(1_700_000_000, 5),
        files: vec![FileLines {
            path: "/p/A.java".into(),
            covered: vec![1],
            partly: vec![],
            missed: vec![2],
        }],
    };
    assert_eq!(history.coverage(root).expect("read"), None);
    history.keep_coverage(root, &past).expect("kept");
    past.name = "Other".into();
    history.keep_coverage(root, &past).expect("kept");
    assert_eq!(history.coverage(root).expect("read"), Some(past));
    history.forget_coverage(root).expect("forgotten");
    assert_eq!(history.coverage(root).expect("read"), None);
}
