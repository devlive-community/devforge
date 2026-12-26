use super::*;

#[test]
fn completions_count_as_the_page_does() {
    let code = "\u{1f600} = 1; imp";
    assert_eq!(characters(code, 11), 10);
    assert_eq!(units(code, 7), 8);
    let answer = json!({
        "matches": ["import", "impl"], "cursor_start": 7, "cursor_end": 10,
        "metadata": { "_jupyter_types_experimental": [{ "text": "import", "type": "keyword" }] },
    });
    let expected = json!([
        { "label": "import", "insert": "import", "from": 8, "to": 11, "kind": "keyword" },
        { "label": "impl", "insert": "impl", "from": 8, "to": 11, "kind": null },
    ]);
    assert_eq!(completions(code, &answer), expected);
}
