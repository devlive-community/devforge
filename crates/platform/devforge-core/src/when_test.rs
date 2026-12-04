use std::collections::HashMap;

use serde_json::{Value, json};

use super::WhenExpr;

fn context() -> HashMap<String, Value> {
    HashMap::from([
        ("editorFocus".into(), json!(true)),
        ("editorLangId".into(), json!("java")),
        ("selectionCount".into(), json!(2)),
        ("projectKinds".into(), json!(["maven", "spring-boot"])),
        ("javaVersion".into(), json!(21)),
        ("readonly".into(), json!(false)),
    ])
}

fn eval(source: &str) -> bool {
    WhenExpr::parse(source).expect("parse").evaluate(&context())
}

#[test]
fn evaluates_logic_and_comparisons() {
    assert!(eval("editorFocus && editorLangId == 'java'"));
    assert!(!eval("editorFocus && !editorFocus"));
    assert!(eval("readonly || selectionCount > 1"));
    assert!(eval("!(readonly) && javaVersion >= 17"));
    assert!(eval("editorLangId != \"kotlin\""));
    assert!(eval(
        "'maven' in projectKinds && 'gradle' not in projectKinds"
    ));
    assert!(eval("javaVersion == '21'"));
    assert!(!eval("missing.key"));
    assert!(eval("!missing.key"));
    assert!(eval("selectionCount < 3 && selectionCount <= 2"));
}

#[test]
fn and_binds_tighter_than_or() {
    assert!(eval("editorFocus || readonly && readonly"));
    assert!(!eval("(editorFocus || readonly) && readonly"));
}

#[test]
fn reports_parse_errors_with_offsets() {
    let cases = [
        ("editorFocus &&", "when.parse.unexpected-end"),
        ("(editorFocus", "when.parse.missing-paren"),
        ("a == 'open", "when.parse.unterminated-string"),
        ("a # b", "when.parse.unexpected-character"),
        ("a b", "when.parse.unexpected-token"),
    ];
    for (source, code) in cases {
        let error = WhenExpr::parse(source).expect_err(source);
        assert_eq!(error.code(), code, "{source}");
    }
}

#[test]
fn lists_referenced_keys() {
    let expr = WhenExpr::parse("a && (b == 1 || !a) && 'x' in c").expect("parse");
    assert_eq!(expr.keys(), ["a", "b", "c"]);
}
