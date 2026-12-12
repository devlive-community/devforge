use devforge_java_parser::parse;

use super::highlights;

/// The texts of the tokens of `text` colored `style`, in order.
fn colored(text: &str, style: &str) -> Vec<String> {
    highlights(&parse(text).syntax())
        .into_iter()
        .filter(|h| h.style == style)
        .flat_map(|h| h.spans)
        .collect::<Vec<_>>()
        .chunks(2)
        .map(|span| text[span[0] as usize..span[1] as usize].to_string())
        .collect()
}

#[test]
fn words_are_keywords_only_where_they_act_as_one() {
    let text = "record R(int var) { void m() { var x = var; for (var.T t : (var a) -> a) {} } }";
    assert_eq!(
        colored(text, "keyword"),
        ["record", "int", "void", "var", "for", "var"],
        "`var` as a name or a package is a name"
    );
}

#[test]
fn annotations_are_told_from_at_interface() {
    let text = "@Override @a.b.C(x = 1) @interface A { int x(); }";
    assert_eq!(
        colored(text, "annotation"),
        ["@", "Override", "@", "a", ".", "b", ".", "C"]
    );
    assert_eq!(colored(text, "keyword"), ["@", "interface", "int"]);
}

#[test]
fn literals_and_comments_have_their_styles() {
    let text = "/** D. */ class A { // c\n  String s = \"x\" + 'y' + \"\"\"\n  t\"\"\"; long n = 1L + 0x2 + 3.0f; boolean b = true; Object o = null; /* b */ }";
    assert_eq!(colored(text, "comment"), ["/** D. */", "// c", "/* b */"]);
    assert_eq!(
        colored(text, "string"),
        ["\"x\"", "'y'", "\"\"\"\n  t\"\"\""]
    );
    assert_eq!(colored(text, "number"), ["1L", "0x2", "3.0f"]);
    assert_eq!(
        colored(text, "keyword"),
        ["class", "long", "boolean", "true", "null"]
    );
}

#[test]
fn styles_without_tokens_are_left_out() {
    let styles: Vec<_> = highlights(&parse("class A {}").syntax())
        .into_iter()
        .map(|h| h.style)
        .collect();
    assert_eq!(styles, ["keyword"]);
}
