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

#[test]
fn a_test_that_passes_and_fails_by_turns_is_known() {
    let history = history();
    let root = Path::new("/p");
    let run = |at, tests: &[(&str, &str)]| {
        history.add_ends(root, at, &ended(tests)).expect("added");
    };
    let all = ended(&[("mended", "passed"), ("turns", "passed"), ("new", "passed")]);
    run(1, &[("mended", "failed"), ("turns", "passed")]);
    run(2, &[("mended", "failed"), ("turns", "failed")]);
    // What did not finish or was skipped is no end.
    run(3, &[("turns", "aborted"), ("mended", "skipped")]);
    assert!(history.unsteady(root, &all).expect("read").is_empty());
    run(4, &[("mended", "passed"), ("turns", "passed")]);
    assert_eq!(history.unsteady(root, &all).expect("read"), ["turns"]);

    let ends = history.ends(root, &all[1]).expect("ends");
    let told: Vec<_> = ends.iter().map(|end| (end.ended, end.passed)).collect();
    assert_eq!(told, [(1, true), (2, false), (4, true)]);
    assert!(
        history
            .ends(Path::new("/q"), &all[1])
            .expect("ends")
            .is_empty()
    );

    // Ten in a row that pass, and it is steady again; only the latest are kept.
    for at in 5..50 {
        run(at, &[("turns", "passed")]);
    }
    assert!(history.unsteady(root, &all).expect("read").is_empty());
    let ends = history.ends(root, &all[1]).expect("ends");
    assert_eq!((ends.len(), ends[0].ended), (30, 20));
}

#[test]
fn cases_of_one_method_are_told_apart_and_ids_may_change() {
    let history = history();
    let root = Path::new("/p");
    let mut nodes = ended(&[("a", "passed"), ("b", "failed")]);
    for node in &mut nodes {
        node.location = Some(json!({ "method": "m" }));
    }
    history.add_ends(root, 1, &nodes).expect("added");
    nodes[0].id = "a, run by another configuration".into();
    for (node, passed) in nodes.iter().zip([true, false]) {
        let ends = history.ends(root, node).expect("ends");
        assert_eq!(ends.iter().map(|e| e.passed).collect::<Vec<_>>(), [passed]);
    }
}
