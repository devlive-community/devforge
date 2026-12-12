use devforge_xml_syntax::kinds::{self};

use super::lex;

/// The tokens of `text` as `KIND:text`, and the lexer's errors.
fn tokens(text: &str) -> (Vec<String>, Vec<&'static str>) {
    let lexed = lex(text);
    let tokens = (0..lexed.len())
        .map(|i| {
            let kind = kinds::name(lexed.kind(i)).unwrap_or("?");
            format!("{kind}:{}", lexed.token_text(i))
        })
        .collect();
    (
        tokens,
        lexed.errors().iter().map(|&(_, code)| code).collect(),
    )
}

#[test]
fn tags_text_and_references() {
    let (tokens, errors) = tokens("<a x=\"1\" y='&amp;'>Tom &amp; Jerry&#169;&#xA9; &x<b/></a>");
    assert_eq!(
        tokens,
        [
            "L_ANGLE:<",
            "NAME:a",
            "WHITESPACE: ",
            "NAME:x",
            "EQ:=",
            "ATTR_VALUE:\"1\"",
            "WHITESPACE: ",
            "NAME:y",
            "EQ:=",
            "ATTR_VALUE:'&amp;'",
            "R_ANGLE:>",
            "TEXT:Tom ",
            "ENTITY_REF:&amp;",
            "TEXT: Jerry",
            "CHAR_REF:&#169;",
            "CHAR_REF:&#xA9;",
            "WHITESPACE: ",
            "TEXT:&x",
            "L_ANGLE:<",
            "NAME:b",
            "EMPTY_TAG_CLOSE:/>",
            "END_TAG_OPEN:</",
            "NAME:a",
            "R_ANGLE:>",
        ]
    );
    assert!(errors.is_empty());
}

#[test]
fn markup_is_one_token_each() {
    let text = "<?xml version=\"1.0\"?>\n<!DOCTYPE a [<!ELEMENT a (#PCDATA)>]>\n<!-- c < d -->\n<a><![CDATA[x < y]]></a>";
    let (tokens, errors) = tokens(text);
    assert_eq!(
        tokens,
        [
            "PI:<?xml version=\"1.0\"?>",
            "WHITESPACE:\n",
            "DOCTYPE:<!DOCTYPE a [<!ELEMENT a (#PCDATA)>]>",
            "WHITESPACE:\n",
            "COMMENT:<!-- c < d -->",
            "WHITESPACE:\n",
            "L_ANGLE:<",
            "NAME:a",
            "R_ANGLE:>",
            "CDATA:<![CDATA[x < y]]>",
            "END_TAG_OPEN:</",
            "NAME:a",
            "R_ANGLE:>",
        ]
    );
    assert!(errors.is_empty());
}

#[test]
fn broken_markup_still_makes_tokens() {
    let (tokens, errors) = tokens("<a x=\"1><b\u{e9} ? /><!-- open");
    assert_eq!(
        tokens,
        [
            "L_ANGLE:<",
            "NAME:a",
            "WHITESPACE: ",
            "NAME:x",
            "EQ:=",
            "ATTR_VALUE:\"1>",
            "L_ANGLE:<",
            "NAME:b\u{e9}",
            "WHITESPACE: ",
            "UNKNOWN:?",
            "WHITESPACE: ",
            "EMPTY_TAG_CLOSE:/>",
            "COMMENT:<!-- open",
        ]
    );
    assert_eq!(
        errors,
        [
            "xml.attribute-unterminated",
            "xml.unexpected-character",
            "xml.comment-unterminated"
        ]
    );
}

#[test]
fn a_byte_order_mark_is_white_space() {
    let (tokens, _) = tokens("\u{feff}<a/>");
    assert_eq!(tokens[0], "WHITESPACE:\u{feff}");
}
