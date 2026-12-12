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

/// The string literals in Rust files under `dir` (tests aside) that start with `prefix`.
fn codes_in(dir: &std::path::Path, prefix: &str, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("source folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            codes_in(&path, prefix, out);
            continue;
        }
        let name = path.to_string_lossy();
        if !name.ends_with(".rs") || name.ends_with("_test.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("source");
        for piece in text.split('"').skip(1).step_by(2) {
            if piece.starts_with(prefix) && !piece.ends_with('.') {
                out.push(piece.to_string());
            }
        }
    }
}

#[test]
fn every_problem_the_front_end_reports_has_an_english_message() {
    let java = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let messages: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(include_str!("../../locales/en.json")).expect("locales");
    let mut codes = vec![
        "syntax.expected".to_string(),
        "syntax.unexpected".to_string(),
        "java.parse.expected-name".to_string(),
    ];
    codes_in(&java.join("java-lexer/src"), "java.lex.", &mut codes);
    codes_in(&java.join("java-parser/src"), "java.parse.", &mut codes);
    assert!(codes.len() > 20, "found the codes: {codes:?}");
    for code in codes {
        assert!(
            messages.contains_key(&code),
            "no English message for {code}"
        );
    }
}
