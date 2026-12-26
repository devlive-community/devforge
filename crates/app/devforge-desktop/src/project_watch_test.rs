use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::ProjectWatch;

#[test]
fn watches_a_project_while_a_window_shows_it() {
    let temp = tempfile::tempdir().expect("temp");
    let changes = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&changes);
    let watches = ProjectWatch::new(move |_, _| {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    watches.watch("one", temp.path());
    watches.watch("two", temp.path());
    watches.watch("one", temp.path());
    assert_eq!(watches.watched(), 1);

    fs::write(temp.path().join("New.java"), "x").expect("write");
    let deadline = Instant::now() + Duration::from_secs(10);
    while changes.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(changes.load(Ordering::SeqCst) > 0, "a change was reported");

    watches.window_closed("one");
    assert_eq!(watches.watched(), 1);
    watches.window_closed("two");
    watches.window_closed("two");
    assert_eq!(watches.watched(), 0);
}
