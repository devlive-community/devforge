//! The XML lexer. Outside tags it reads text, references, comments, CDATA sections,
//! processing instructions and declarations; inside a tag, from its `<` or `</` to its `>` or
//! `/>`, names, `=`, quoted values and white space. A `<` inside a tag ends the tag that was
//! never finished. Every byte goes into some token, and broken markup is a token with an error.

use devforge_parser_kit::Lexed;
use devforge_syntax::SyntaxKind;
use devforge_xml_syntax::kinds::{
    ATTR_VALUE, CDATA, CHAR_REF, COMMENT, DOCTYPE, EMPTY_TAG_CLOSE, END_TAG_OPEN, ENTITY_REF, EQ,
    L_ANGLE, NAME, PI, R_ANGLE, TEXT, UNKNOWN, WHITESPACE,
};

/// Cuts an XML document into tokens, trivia included.
pub fn lex(text: &str) -> Lexed<'_> {
    let mut lexed = Lexed::new(text);
    let mut pos = 0;
    // A byte order mark at the start is not text.
    if text.starts_with('\u{feff}') {
        lexed.push(WHITESPACE, '\u{feff}'.len_utf8());
        pos = '\u{feff}'.len_utf8();
    }
    let mut in_tag = false;
    while pos < text.len() {
        let rest = &text[pos..];
        if in_tag && rest.starts_with('<') {
            in_tag = false;
            continue;
        }
        let (kind, len, error) = if in_tag {
            tag_token(rest)
        } else {
            content_token(rest)
        };
        lexed.push(kind, len);
        if let Some(code) = error {
            lexed.error(code);
        }
        if kind == L_ANGLE || kind == END_TAG_OPEN {
            in_tag = true;
        } else if kind == R_ANGLE || kind == EMPTY_TAG_CLOSE {
            in_tag = false;
        }
        pos += len;
    }
    lexed
}

type Token = (SyntaxKind, usize, Option<&'static str>);

fn content_token(rest: &str) -> Token {
    if rest.starts_with("<!--") {
        return delimited(rest, 4, "-->", COMMENT, "xml.comment-unterminated", false);
    }
    if rest.starts_with("<![CDATA[") {
        return delimited(rest, 9, "]]>", CDATA, "xml.cdata-unterminated", false);
    }
    if rest.starts_with("<!") {
        return declaration(rest);
    }
    if rest.starts_with("<?") {
        return delimited(rest, 2, "?>", PI, "xml.instruction-unterminated", true);
    }
    if rest.starts_with("</") {
        return (END_TAG_OPEN, 2, None);
    }
    if rest.starts_with('<') {
        return (L_ANGLE, 1, None);
    }
    if rest.starts_with('&')
        && let Some(token) = reference(rest)
    {
        return token;
    }
    // Text up to the next markup or reference; a `&` that starts none is text.
    let first = rest.chars().next().map_or(1, char::len_utf8);
    let end = rest[first..]
        .find(['<', '&'])
        .map_or(rest.len(), |at| at + first);
    let kind = if rest[..end].chars().all(char::is_whitespace) {
        WHITESPACE
    } else {
        TEXT
    };
    (kind, end, None)
}

/// Markup from its opening (`open` bytes) to past `close`. Unclosed, it runs to the end, or
/// with `stop_at_tag` to the next `<`.
fn delimited(
    rest: &str,
    open: usize,
    close: &str,
    kind: SyntaxKind,
    error: &'static str,
    stop_at_tag: bool,
) -> Token {
    match rest[open..].find(close) {
        Some(at) => (kind, open + at + close.len(), None),
        None => {
            let end = if stop_at_tag {
                rest[open..].find('<').map_or(rest.len(), |at| open + at)
            } else {
                rest.len()
            };
            (kind, end, Some(error))
        }
    }
}

/// `<!DOCTYPE …>` and other declarations, their internal subset in `[…]` and quoted parts
/// included. Unclosed, it stops before a `<` outside the subset.
fn declaration(rest: &str) -> Token {
    let mut depth = 0usize;
    let mut quote = None;
    for (at, c) in rest.char_indices().skip(2) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '[') => depth += 1,
            (None, ']') => depth = depth.saturating_sub(1),
            (None, '>') if depth == 0 => return (DOCTYPE, at + 1, None),
            (None, '<') if depth == 0 => {
                return (DOCTYPE, at, Some("xml.declaration-unterminated"));
            }
            _ => {}
        }
    }
    (DOCTYPE, rest.len(), Some("xml.declaration-unterminated"))
}

/// `&name;`, `&#10;` or `&#xA;`.
fn reference(rest: &str) -> Option<Token> {
    let body = &rest[1..];
    let (kind, digits) = if let Some(hex) = body.strip_prefix("#x") {
        (
            CHAR_REF,
            2 + hex.chars().take_while(char::is_ascii_hexdigit).count(),
        )
    } else if let Some(decimal) = body.strip_prefix('#') {
        (
            CHAR_REF,
            1 + decimal.chars().take_while(char::is_ascii_digit).count(),
        )
    } else {
        let name: usize = body
            .char_indices()
            .take_while(|&(at, c)| {
                if at == 0 {
                    is_name_start(c)
                } else {
                    is_name_char(c)
                }
            })
            .map(|(_, c)| c.len_utf8())
            .sum();
        (ENTITY_REF, name)
    };
    let minimum = if kind == CHAR_REF { 2 } else { 1 };
    let ok = digits >= minimum
        && body[digits..].starts_with(';')
        && !(kind == CHAR_REF && body[..digits].ends_with('x'));
    ok.then_some((kind, digits + 2, None))
}

fn tag_token(rest: &str) -> Token {
    let first = rest.chars().next().unwrap_or(' ');
    if first.is_whitespace() {
        let end = rest
            .find(|c: char| !c.is_whitespace())
            .unwrap_or(rest.len());
        return (WHITESPACE, end, None);
    }
    if rest.starts_with("/>") {
        return (EMPTY_TAG_CLOSE, 2, None);
    }
    match first {
        '>' => (R_ANGLE, 1, None),
        '=' => (EQ, 1, None),
        '"' | '\'' => {
            // A value ends at its quote; `<` cannot be in one, so a value without its quote
            // stops there.
            match rest[1..].find([first, '<']) {
                Some(at) if rest[1 + at..].starts_with(first) => (ATTR_VALUE, at + 2, None),
                Some(at) => (ATTR_VALUE, at + 1, Some("xml.attribute-unterminated")),
                None => (ATTR_VALUE, rest.len(), Some("xml.attribute-unterminated")),
            }
        }
        c if is_name_start(c) => {
            let end = rest.find(|c: char| !is_name_char(c)).unwrap_or(rest.len());
            (NAME, end, None)
        }
        c => (UNKNOWN, c.len_utf8(), Some("xml.unexpected-character")),
    }
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == ':' || (!c.is_ascii() && !c.is_whitespace())
}

fn is_name_char(c: char) -> bool {
    is_name_start(c) || c.is_ascii_digit() || c == '-' || c == '.'
}

#[cfg(test)]
#[path = "lexer_test.rs"]
mod tests;
