use serde_json::json;

use super::analyze;

#[test]
fn the_answer_has_the_shape_of_the_platforms_structure() {
    let text = "class A {\n  int x = 1;\n}";
    let answer = serde_json::to_value(analyze(text)).expect("serializes");
    assert_eq!(
        answer,
        json!({
            "folds": [[8, 23]],
            "pairs": [{"open": [8, 9], "close": [23, 24]}],
            "highlights": [
                {"style": "keyword", "spans": [0, 5, 12, 15]},
                {"style": "number", "spans": [20, 21]},
            ],
        })
    );
}

#[test]
fn any_text_gets_an_answer() {
    for text in [
        "",
        "}",
        "class",
        "@",
        "/*",
        "\"",
        "class A { void m( { } }",
        "<<>>",
    ] {
        let answer = analyze(text);
        for span in &answer.folds {
            assert!(span.start <= span.end && span.end as usize <= text.len());
        }
    }
}
