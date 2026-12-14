use serde_json::json;

use super::{SAME, category, fingerprint};

#[test]
fn answers_are_sorted_by_how_they_differ() {
    let a = json!("Main.java:3");
    let (b, c, d) = (json!("B.java:1"), json!("C.java:2"), json!("D.java:4"));
    assert_eq!(category(&json!([a, b]), &json!([a, b])), SAME);
    assert_eq!(
        category(&json!([a]), &json!({ "error": "lsp.timeout" })),
        "failed:lsp.timeout"
    );
    for nothing in [json!(null), json!([]), json!(""), json!({})] {
        assert_eq!(category(&json!([a]), &nothing), "other-empty", "{nothing}");
    }
    assert_eq!(category(&json!([a, b]), &json!([a])), "other-fewer");
    assert_eq!(category(&json!([a]), &json!([a, c])), "other-more");
    assert_eq!(category(&json!([a, b]), &json!([a, c])), "overlap");
    assert_eq!(category(&json!([b]), &json!([d])), "disjoint");
    assert_eq!(category(&json!("one text"), &json!("another")), "different");
}

#[test]
fn a_file_is_named_by_its_text_alone() {
    let named = fingerprint("class A {}");
    assert_eq!(named.len(), 16);
    assert!(named.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(named, fingerprint("class A {}"));
    assert_ne!(named, fingerprint("class B {}"));
}
