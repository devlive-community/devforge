use devforge_syntax::{SyntaxNode, WalkEvent};

use super::parse;

fn shape(node: &SyntaxNode) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for event in node.preorder_with_tokens() {
        match event {
            WalkEvent::Enter(element) => {
                if let Some(token) = element.as_token() {
                    if token.kind() != devforge_json_syntax::kinds::WHITESPACE {
                        out.push_str(&format!("{}{:?}\n", "  ".repeat(depth), token.text()));
                    }
                } else {
                    let name = devforge_json_syntax::kinds::name(element.kind()).unwrap_or("ERROR");
                    out.push_str(&format!("{}{name}\n", "  ".repeat(depth)));
                }
                depth += 1;
            }
            WalkEvent::Leave(_) => depth -= 1,
        }
    }
    out
}

fn codes(text: &str) -> Vec<&'static str> {
    parse(text).errors.iter().map(|e| e.code).collect()
}

#[test]
fn objects_arrays_and_literals() {
    let parse = parse("{\"a\": [1, true], \"b\": {}}");
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    assert_eq!(
        shape(&parse.syntax()),
        "FILE\n  OBJECT\n    \"{\"\n    MEMBER\n      MEMBER_NAME\n        \"\\\"a\\\"\"\n      \":\"\n      ARRAY\n        \"[\"\n        LITERAL\n          \"1\"\n        \",\"\n        LITERAL\n          \"true\"\n        \"]\"\n    \",\"\n    MEMBER\n      MEMBER_NAME\n        \"\\\"b\\\"\"\n      \":\"\n      OBJECT\n        \"{\"\n        \"}\"\n    \"}\"\n"
    );
}

#[test]
fn comments_and_trailing_commas_are_syntax_the_file_decides_on() {
    assert!(codes("// c\n{\"a\": 1, /* d */ \"b\": [2,],}\n").is_empty());
}

#[test]
fn mistakes_are_reported_and_read_past() {
    assert_eq!(codes("{\"a\": 1 \"b\": 2}"), ["json.comma-expected"]);
    assert_eq!(codes("{\"a\" 1}"), ["json.colon-expected"]);
    assert_eq!(codes("{a: 1}"), ["json.key-not-string"]);
    assert_eq!(codes("{\"a\": }"), ["json.value-expected"]);
    assert_eq!(codes("[1,,2]"), ["json.value-expected"]);
    assert_eq!(codes("[yes]"), ["json.unknown-word"]);
    assert_eq!(codes("{} {}"), ["json.end-expected"]);
    assert_eq!(codes("{\"a\": [1}"), ["syntax.expected"]);
    assert_eq!(codes("{\"a\": 1"), ["syntax.expected"]);
    assert_eq!(codes("[1, {\"b\": 2]"), ["syntax.expected"]);
}

#[test]
fn every_text_reads_back_whole() {
    for text in [
        "",
        "{",
        "}",
        "[",
        "]",
        ":",
        ",",
        "{,}",
        "[,]",
        "{\"a\"}",
        "{\"a\":}",
        "{:1}",
        "\"",
        "/*",
        "{\"a\": [}",
        "]]]{",
        "1 2 3",
        "{\"a\":1,,\"b\":2}",
        "\u{feff}{}",
    ] {
        assert_eq!(parse(text).syntax().text(), text, "{text:?}");
    }
}

#[test]
fn deep_nesting_is_reported_not_overflowing() {
    let text = format!("{}{}", "[".repeat(2000), "]".repeat(2000));
    let parse = parse(&text);
    assert_eq!(parse.syntax().text(), text);
    assert!(parse.errors.iter().any(|e| e.code == "json.too-deep"));
}
