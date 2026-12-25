use super::{Outcome, table};

#[test]
fn the_table_lists_cases_failures_and_totals() {
    let outcomes = [
        Outcome {
            case: "rename".into(),
            passed: true,
            skipped: false,
            finish: "done".into(),
            turns: 3,
            input_tokens: 100,
            output_tokens: 10,
            failures: vec![],
        },
        Outcome {
            case: "create-file".into(),
            passed: false,
            skipped: false,
            finish: "error".into(),
            turns: 1,
            input_tokens: 50,
            output_tokens: 5,
            failures: vec!["src/util.js is missing".into()],
        },
    ];
    let text = table(&outcomes);
    assert!(text.contains("rename       pass        3"), "{text}");
    assert!(text.contains("- src/util.js is missing"), "{text}");
    assert!(
        text.ends_with("1/2 passed, 4 turns, 150 input and 15 output tokens\n"),
        "{text}"
    );
}
