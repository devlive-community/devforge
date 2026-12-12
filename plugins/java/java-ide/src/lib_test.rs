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
            "outline": [{
                "name": "A", "detail": null, "kind": "class", "start": 6, "end": 24,
                "children": [{
                    "name": "x", "detail": "int", "kind": "field", "start": 16, "end": 22,
                    "children": [],
                }],
            }],
            "ranges": [[0, 24], [8, 24], [12, 22], [16, 21]],
            "diagnostics": [],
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

#[test]
fn deep_and_long_inputs_are_read_in_one_pass() {
    let n = 5000;
    let chain = format!("class A {{ String s = {}\"\"; }}", "\"x\" + ".repeat(n));
    let parens = format!("class A {{ int x = {}1{}; }}", "(".repeat(n), ")".repeat(n));
    let types = format!(
        "class A {{ {} }}",
        "class B { ".repeat(400) + &"}".repeat(400)
    );
    for text in [chain, parens, types] {
        let started = std::time::Instant::now();
        let answer = analyze(&text);
        assert!(!answer.ranges.is_empty() && !answer.outline.is_empty());
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "too slow"
        );
    }
}
