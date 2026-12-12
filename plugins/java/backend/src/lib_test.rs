use serde_json::json;

use super::analyze;

#[test]
fn analyze_answers_the_structure_of_the_text() {
    let answer =
        analyze(json!({"path": "/p/A.java", "version": 3, "text": "class A {}"})).expect("answers");
    assert_eq!(answer["pairs"], json!([{"open": [8, 9], "close": [9, 10]}]));
    assert_eq!(
        answer["highlights"],
        json!([{"style": "keyword", "spans": [0, 5]}])
    );
    assert_eq!(answer["folds"], json!([]));
}

#[test]
fn analyze_refuses_arguments_without_text() {
    let error = analyze(json!({"path": "/p/A.java"})).expect_err("no text");
    assert_eq!(error.code(), "plugin.params.invalid");
}
