use std::sync::Arc;

use devforge_plugin_manager::DisabledList;
use devforge_store::Store;

use super::Onboarding;
use crate::plugins::tests::{catalog, fixture};

const MEMBERS: &str = r#"{ id = "org.example.html", version = "^1" }"#;

#[test]
fn the_stacks_are_offered_only_when_the_catalog_has_packs() {
    let f = fixture("en-US");
    assert!(f.load(&DisabledList::default()).is_empty());
    let store = Arc::new(Store::in_memory().expect("store"));
    let onboarding = Onboarding::new(Arc::clone(&store), Arc::clone(&f.plugins)).expect("new");
    assert!(!onboarding.should_offer(), "nothing to offer");

    catalog(&f, MEMBERS);
    assert!(onboarding.should_offer());
}

#[test]
fn the_stacks_are_not_offered_again_once_finished() {
    let f = fixture("en-US");
    assert!(f.load(&DisabledList::default()).is_empty());
    catalog(&f, MEMBERS);
    let store = Arc::new(Store::in_memory().expect("store"));
    let onboarding = Onboarding::new(Arc::clone(&store), Arc::clone(&f.plugins)).expect("new");
    assert!(onboarding.should_offer());
    onboarding.finish().expect("finish");
    onboarding.finish().expect("finish twice");
    assert!(!onboarding.should_offer());

    let again = Onboarding::new(store, Arc::clone(&f.plugins)).expect("reopen");
    assert!(!again.should_offer(), "kept in the store");
}
