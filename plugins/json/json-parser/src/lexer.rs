//! The JSON lexer. Besides JSON's own tokens it reads what files written for people often
//! hold: `//` and `/* */` comments, single-quoted strings and bare words, so that the parser
//! and the editor can say what is wrong with them rather than stumble.

use devforge_json_syntax::kinds::{
    COLON, COMMA, COMMENT, L_BRACK, L_CURLY, NUMBER, R_BRACK, R_CURLY, STRING, WHITESPACE, WORD,
};
use devforge_parser_kit::Lexed;
use devforge_syntax::SyntaxKind;

/// Cuts JSON text into tokens, trivia included.
pub fn lex(text: &str) -> Lexed<'_> {
    let mut lexed = Lexed::new(text);
    let mut pos = 0;
    while pos < text.len() {
        let (kind, len, error) = token(&text[pos..]);
        lexed.push(kind, len);
        if let Some(code) = error {
            lexed.error(code);
        }
        pos += len;
    }
    lexed
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The token at the start of `rest`: its kind, its length and what is wrong with it.
fn token(rest: &str) -> (SyntaxKind, usize, Option<&'static str>) {
    let c = rest.chars().next().unwrap_or(' ');
    match c {
        ' ' | '\t' | '\r' | '\n' | '\u{feff}' => {
            let len = rest
                .find(|c| !matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{feff}'))
                .unwrap_or(rest.len());
            (WHITESPACE, len, None)
        }
        '{' => (L_CURLY, 1, None),
        '}' => (R_CURLY, 1, None),
        '[' => (L_BRACK, 1, None),
        ']' => (R_BRACK, 1, None),
        ':' => (COLON, 1, None),
        ',' => (COMMA, 1, None),
        '"' | '\'' => string(rest, c),
        '/' if rest.starts_with("//") => {
            (COMMENT, rest.find(['\n', '\r']).unwrap_or(rest.len()), None)
        }
        '/' if rest.starts_with("/*") => match rest[2..].find("*/") {
            Some(at) => (COMMENT, at + 4, None),
            None => (COMMENT, rest.len(), Some("json.unterminated-comment")),
        },
        '-' | '+' | '.' | '0'..='9' => number(rest),
        _ if is_word_char(c) => (
            WORD,
            rest.find(|c| !is_word_char(c)).unwrap_or(rest.len()),
            None,
        ),
        _ => (WORD, c.len_utf8(), Some("json.unexpected-character")),
    }
}

/// A string from its quote: to the closing quote, or to the end of its line.
fn string(rest: &str, quote: char) -> (SyntaxKind, usize, Option<&'static str>) {
    let mut error = (quote == '\'').then_some("json.single-quoted");
    let mut chars = rest.char_indices().skip(1);
    while let Some((at, c)) = chars.next() {
        match c {
            _ if c == quote => return (STRING, at + 1, error),
            '\n' | '\r' => return (STRING, at, Some("json.unterminated-string")),
            '\\' => match chars.next() {
                Some((_, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't')) => {}
                Some((_, '\'')) if quote == '\'' => {}
                Some((at, 'u')) => {
                    let hex = rest.get(at + 1..at + 5).unwrap_or("");
                    if hex.len() == 4 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                        chars.nth(3);
                    } else {
                        error = error.or(Some("json.bad-escape"));
                    }
                }
                Some((_, '\n' | '\r')) | None => {
                    return (
                        STRING,
                        rest.len().min(at + 1),
                        Some("json.unterminated-string"),
                    );
                }
                Some(_) => error = error.or(Some("json.bad-escape")),
            },
            '\u{0}'..='\u{1f}' => error = error.or(Some("json.control-character")),
            _ => {}
        }
    }
    (STRING, rest.len(), Some("json.unterminated-string"))
}

/// A number: the longest run of what numbers are made of, checked against JSON's grammar
/// (`-`? int frac? exp?, no leading zeros, no `+`, no hex).
fn number(rest: &str) -> (SyntaxKind, usize, Option<&'static str>) {
    let len = rest
        .char_indices()
        .find(|&(at, c)| {
            !(c.is_ascii_alphanumeric()
                || c == '.'
                || ((c == '-' || c == '+')
                    && (at == 0 || matches!(rest.as_bytes()[at - 1], b'e' | b'E'))))
        })
        .map_or(rest.len(), |(at, _)| at);
    let len = len.max(1);
    let error = (!is_json_number(&rest[..len])).then_some("json.bad-number");
    (NUMBER, len, error)
}

fn is_json_number(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = usize::from(bytes.first() == Some(&b'-'));
    let digits = |i: &mut usize| {
        let start = *i;
        while bytes.get(*i).is_some_and(u8::is_ascii_digit) {
            *i += 1;
        }
        *i - start
    };
    match bytes.get(i) {
        Some(b'0') => i += 1,
        Some(b'1'..=b'9') => {
            digits(&mut i);
        }
        _ => return false,
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        if digits(&mut i) == 0 {
            return false;
        }
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(bytes.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        if digits(&mut i) == 0 {
            return false;
        }
    }
    i == bytes.len()
}

#[cfg(test)]
#[path = "lexer_test.rs"]
mod tests;
