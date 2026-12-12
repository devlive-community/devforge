use super::text_edits;

/// `old` with `edits` applied, from the end so the ranges stay right.
fn apply(old: &str, edits: &[(std::ops::Range<usize>, String)]) -> String {
    let mut text = old.to_string();
    for (range, insert) in edits.iter().rev() {
        text.replace_range(range.clone(), insert);
    }
    text
}

#[test]
fn whitespace_changes_are_edits_of_their_own() {
    let old = "class A{\n  int x=1;\n}";
    let new = "class A {\n    int x = 1;\n}\n";
    let edits = text_edits(old, new);
    assert_eq!(apply(old, &edits), new);
    assert_eq!(
        edits,
        [
            (7..7, " ".to_string()),
            (11..11, "  ".to_string()),
            (16..16, " ".to_string()),
            (17..17, " ".to_string()),
            (21..21, "\n".to_string()),
        ]
    );
}

#[test]
fn other_changes_are_one_edit_between_the_common_ends() {
    let old = "a(b, c);";
    let new = "a(b, c, d);";
    assert_eq!(text_edits(old, new), [(6..6, ", d".to_string())]);
    let old = "é1x";
    let new = "é2x";
    assert_eq!(text_edits(old, new), [(2..3, "2".to_string())]);
    assert!(text_edits("same", "same").is_empty());
    assert_eq!(apply("", &text_edits("", "new")), "new");
}

#[test]
fn edits_rebuild_the_new_text_whatever_the_two_texts() {
    let texts = [
        "",
        " ",
        "a",
        "a b",
        " a\tb\n",
        "ab",
        "b a",
        "é é",
        "\r\n x \r\n",
    ];
    for old in texts {
        for new in texts {
            assert_eq!(apply(old, &text_edits(old, new)), new, "{old:?} → {new:?}");
        }
    }
}
