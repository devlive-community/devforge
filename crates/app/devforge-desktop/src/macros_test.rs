use std::sync::Arc;

use devforge_store::Store;
use serde_json::json;

use super::{Macros, NAME_LIMIT};

#[test]
fn the_last_one_and_the_named_ones_are_kept() {
    let macros = Macros::new(Arc::new(Store::in_memory().expect("store"))).expect("macros");
    let step = |text: &str| vec![json!({ "kind": "text", "text": text })];
    macros.save(" quote ", step("q")).expect("save");
    macros.record(step("a")).expect("record");
    macros.record(step("b")).expect("record again");
    macros.save("quote", step("r")).expect("replace");

    let listed = macros.list().expect("list");
    let seen: Vec<_> = listed
        .iter()
        .map(|kept| (kept.name.as_str(), kept.steps[0]["text"].as_str()))
        .collect();
    assert_eq!(seen, [("", Some("b")), ("quote", Some("r"))]);

    macros.delete(listed[0].id).expect("delete");
    assert_eq!(macros.list().expect("list").len(), 1);
    for wrong in [" ".to_string(), "n".repeat(NAME_LIMIT + 1)] {
        let error = macros.save(&wrong, step("x")).expect_err("no name");
        assert_eq!(error.code(), "macros.name-invalid");
    }
}
