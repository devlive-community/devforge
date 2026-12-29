use devforge_ai::agent::{Call, Risk};
use serde_json::json;

use super::{Seen, TOLD};

fn call(path: &str, risk: Risk) -> Call {
    Call {
        id: "1".into(),
        name: "read_file".into(),
        input: json!({ "path": path }),
        risk,
    }
}

#[test]
fn the_same_answer_is_not_given_twice() {
    let mut seen = Seen::default();
    let text = "x".repeat(1000);
    let a = call("a", Risk::Read);
    assert_eq!(seen.told(&a, text.clone()), text);
    assert_eq!(seen.told(&a, text.clone()), TOLD);
    // Another file, and one that changed since, are read.
    assert_eq!(seen.told(&call("b", Risk::Read), text.clone()), text);
    let changed = "y".repeat(1000);
    assert_eq!(seen.told(&a, changed.clone()), changed);
    assert_eq!(seen.told(&a, changed.clone()), TOLD);
    // A model that insists gets it.
    assert_eq!(seen.told(&a, changed.clone()), changed);
    assert_eq!(seen.told(&a, changed), TOLD);
}

#[test]
fn what_is_short_or_gone_or_acts_is_given_again() {
    let mut seen = Seen::default();
    let text = "x".repeat(1000);
    let a = call("a", Risk::Read);
    seen.told(&a, text.clone());
    seen.clear();
    assert_eq!(seen.told(&a, text.clone()), text);
    let short = call("short", Risk::Read);
    seen.told(&short, "ok".into());
    assert_eq!(seen.told(&short, "ok".into()), "ok");
    let acts = call("a", Risk::Execute);
    seen.told(&acts, text.clone());
    assert_eq!(seen.told(&acts, text.clone()), text);
}
