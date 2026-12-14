use serde_json::{Value, json};

use super::Report;
use crate::record::{Record, category};

fn record(capability: &str, used: Value, other: Value) -> Record {
    Record {
        at: 0,
        capability: capability.into(),
        language: "java".into(),
        used: "native".into(),
        other: "jdtls".into(),
        file: "0011223344556677".into(),
        category: category(&used, &other),
        used_answer: used,
        other_answer: other,
    }
}

#[test]
fn differences_are_counted_by_capability_and_kind() {
    let records = [
        record("definition", json!(["A:1"]), json!(["A:1"])),
        record("definition", json!(["A:1"]), json!(["B:2"])),
        record("definition", json!(["A:1"]), json!(["C:3"])),
        record(
            "definition",
            json!(["A:1"]),
            json!({ "error": "lsp.timeout" }),
        ),
        record("hover", json!("String"), json!("String")),
    ];
    let report = Report::new(&records);
    assert_eq!(report.totals(), (5, 3));
    let definition = &report.capabilities[0];
    assert_eq!(definition.capability, "definition");
    assert_eq!((definition.compared, definition.differ), (4, 3));
    assert!((definition.difference_rate() - 0.75).abs() < 1e-9);
    let kinds: Vec<(&str, usize)> = definition
        .categories
        .iter()
        .map(|c| (c.category.as_str(), c.count))
        .collect();
    assert_eq!(kinds, [("disjoint", 2), ("failed:lsp.timeout", 1)]);
    // The latest of a kind is its example.
    assert_eq!(
        definition.categories[0].example.other_answer,
        json!(["C:3"])
    );
    assert!(report.capabilities[1].categories.is_empty());

    let text = report.render(1, 12);
    let row = |words: [&str; 4]| {
        text.lines()
            .any(|line| line.split_whitespace().eq(words.iter().copied()))
    };
    assert!(row(["definition", "4", "3", "75.00%"]), "{text}");
    assert!(row(["total", "5", "3", "60.00%"]), "{text}");
    assert!(text.contains("disjoint"), "{text}");
    assert!(
        !text.contains("failed:lsp.timeout"),
        "only the top kind: {text}"
    );
    assert!(text.contains("native (java): [\"A:1\"]"), "{text}");
    assert_eq!(Report::new(&[]).render(5, 80), "no shadow records\n");
}

#[test]
fn long_answers_are_cut() {
    let long = json!(["x".repeat(50)]);
    let report = Report::new(&[record("completion", long.clone(), json!(["y"]))]);
    let text = report.render(5, 10);
    assert!(text.contains("[\"xxxxxxx…"), "{text}");
}
