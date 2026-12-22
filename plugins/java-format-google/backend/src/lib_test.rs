use serde_json::{Map, Value, json};

use super::{FIX_IMPORTS_KEY, STYLE_KEY, answer, exports, request};

fn settings(values: Value) -> Map<String, Value> {
    values.as_object().cloned().unwrap_or_default()
}

#[test]
fn files_are_left_to_others_until_a_style_is_chosen() {
    assert_eq!(request(&settings(json!({})), "class A {}"), None);
    assert_eq!(
        request(&settings(json!({ STYLE_KEY: "off" })), "class A {}"),
        None
    );
    assert_eq!(
        request(&settings(json!({ STYLE_KEY: "aosp" })), "class A {}"),
        Some(json!({ "text": "class A {}", "style": "aosp", "fixImports": true }))
    );
    let kept = settings(json!({ STYLE_KEY: "google", FIX_IMPORTS_KEY: false }));
    assert_eq!(
        request(&kept, "").map(|r| r["fixImports"].clone()),
        Some(json!(false))
    );
}

#[test]
fn a_text_with_syntax_errors_is_not_formatted() {
    assert_eq!(
        answer(&json!({ "text": "a" })).expect("text"),
        json!({ "text": "a" })
    );
    assert_eq!(
        answer(&json!({ "broken": true })).expect("reason"),
        json!({ "reason": "format.syntax-errors" })
    );
    assert!(answer(&json!({})).is_err());
}

#[test]
fn the_compilers_packages_are_opened() {
    assert!(exports().contains(&"jdk.compiler/com.sun.tools.javac.parser".to_string()));
}
