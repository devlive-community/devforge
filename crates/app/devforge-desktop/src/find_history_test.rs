use std::sync::Arc;

use devforge_store::Store;

use super::{FindHistory, KEPT, LONGEST};

#[test]
fn the_last_search_is_first_and_each_is_kept_once() {
    let history = FindHistory::new(Arc::new(Store::in_memory().expect("store"))).expect("history");
    for text in ["a", "b", " ", "a", &"x".repeat(LONGEST + 1)] {
        history.remember(text).expect("remember");
    }
    assert_eq!(history.list().expect("list"), ["a", "b"]);
    for n in 0..KEPT + 5 {
        history.remember(&format!("n{n}")).expect("remember");
    }
    let listed = history.list().expect("list");
    assert_eq!(listed.len(), KEPT as usize);
    assert_eq!(listed[0], format!("n{}", KEPT + 4));
}
