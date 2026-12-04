use std::thread;

use super::CancellationToken;

#[test]
fn starts_uncancelled_and_cancels() {
    let token = CancellationToken::new();
    assert!(token.check().is_ok());
    token.cancel();
    assert!(token.is_cancelled());
    let error = token.check().expect_err("cancelled");
    assert!(error.is_cancelled());
}

#[test]
fn clones_share_state() {
    let token = CancellationToken::new();
    let clone = token.clone();
    clone.cancel();
    assert!(token.is_cancelled());
}

#[test]
fn parent_cancellation_reaches_all_descendants() {
    let root = CancellationToken::new();
    let child = root.child();
    let grandchild = child.child();
    root.cancel();
    assert!(child.is_cancelled());
    assert!(grandchild.is_cancelled());
}

#[test]
fn child_cancellation_does_not_reach_parent_or_siblings() {
    let root = CancellationToken::new();
    let first = root.child();
    let second = root.child();
    first.cancel();
    assert!(first.is_cancelled());
    assert!(!root.is_cancelled());
    assert!(!second.is_cancelled());
}

#[test]
fn cancellation_is_visible_across_threads() {
    let token = CancellationToken::new();
    let worker = token.child();
    let handle = thread::spawn(move || {
        while !worker.is_cancelled() {
            thread::yield_now();
        }
        worker.check()
    });
    token.cancel();
    let result = handle.join().expect("worker thread");
    assert!(result.expect_err("cancelled").is_cancelled());
}
