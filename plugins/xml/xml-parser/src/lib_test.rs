use devforge_syntax::{SyntaxNode, WalkEvent};

use super::parse;

/// The tree as nested `KIND` lines with tokens, for comparing shapes.
fn tree(node: &SyntaxNode) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for event in node.preorder_with_tokens() {
        match event {
            WalkEvent::Enter(element) => {
                let name = devforge_xml_syntax::kinds::name(element.kind()).unwrap_or("ERROR");
                match element.as_token() {
                    Some(token) => out.push_str(&format!(
                        "{}{name} {:?}\n",
                        "  ".repeat(depth),
                        token.text()
                    )),
                    None => out.push_str(&format!("{}{name}\n", "  ".repeat(depth))),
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
fn elements_nest_with_their_attributes() {
    let text = "<a k=\"v\"><b/>t</a>";
    let parse = parse(text);
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    assert_eq!(
        tree(&parse.syntax()),
        "DOCUMENT\n  ELEMENT\n    START_TAG\n      L_ANGLE \"<\"\n      NAME \"a\"\n      WHITESPACE \" \"\n      ATTRIBUTE\n        NAME \"k\"\n        EQ \"=\"\n        ATTR_VALUE \"\\\"v\\\"\"\n      R_ANGLE \">\"\n    ELEMENT\n      EMPTY_TAG\n        L_ANGLE \"<\"\n        NAME \"b\"\n        EMPTY_TAG_CLOSE \"/>\"\n    TEXT \"t\"\n    END_TAG\n      END_TAG_OPEN \"</\"\n      NAME \"a\"\n      R_ANGLE \">\"\n"
    );
}

#[test]
fn mistakes_are_reported_and_read_past() {
    // An inner element left open ends with its parent; a stray end tag closes nothing.
    assert_eq!(
        codes("<a><b></a></c>"),
        ["xml.unclosed", "xml.unexpected-close"]
    );
    assert_eq!(
        codes("<a x>"),
        ["xml.attribute-value-missing", "xml.unclosed"]
    );
    assert_eq!(codes("< >x"), ["xml.name-expected"]);
    assert_eq!(codes("<a <b/></a>"), ["xml.tag-unterminated"]);
    assert_eq!(codes("<a></a b>"), ["xml.end-tag-extra"]);
    assert_eq!(codes("<a =\"v\"/>"), ["xml.attribute-name-expected"]);
}

#[test]
fn every_text_reads_back_whole() {
    for text in [
        "",
        "<",
        "</",
        "<a",
        "<a b='",
        "&",
        "<!",
        "<?",
        "<a></b></a>",
        "x <y> &z; </y> <![CDATA[",
        "<\u{e9}l\u{e9}ment attr\u{e9}=\"\u{e9}\"/>",
    ] {
        assert_eq!(parse(text).syntax().text(), text);
    }
}

#[test]
fn deep_documents_parse_without_recursion() {
    let n = 100_000;
    let text = format!("{}{}", "<a>".repeat(n), "</a>".repeat(n));
    let parse = parse(&text);
    assert!(parse.errors.is_empty());
    assert_eq!(parse.syntax().text().len(), text.len());
}
