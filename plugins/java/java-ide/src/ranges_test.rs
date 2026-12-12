use devforge_java_parser::parse;

use super::ranges;
use crate::pairs;

/// The texts of the selection ranges of `text` that hold `offset`, smallest first.
fn around(text: &str, offset: u32) -> Vec<&str> {
    let root = parse(text).syntax();
    let mut spans: Vec<_> = ranges(&root, &pairs(&root))
        .into_iter()
        .filter(|s| s.start <= offset && offset <= s.end)
        .collect();
    spans.sort_by_key(|s| s.end - s.start);
    spans
        .into_iter()
        .map(|s| &text[s.start as usize..s.end as usize])
        .collect()
}

#[test]
fn a_selection_grows_through_the_tree_and_the_insides_of_brackets_and_strings() {
    //          0         1         2         3
    //          0123456789012345678901234567890123456789
    let text = "class A { int x = f(\"hi\", ( b + c )); }";
    let grown = around(text, 21);
    assert_eq!(
        grown,
        [
            "hi",
            "\"hi\"",
            "\"hi\", ( b + c )",
            "(\"hi\", ( b + c ))",
            "f(\"hi\", ( b + c ))",
            "x = f(\"hi\", ( b + c ))",
            "int x = f(\"hi\", ( b + c ));",
            "{ int x = f(\"hi\", ( b + c )); }",
            "class A { int x = f(\"hi\", ( b + c )); }",
        ],
        "each range once"
    );
}
