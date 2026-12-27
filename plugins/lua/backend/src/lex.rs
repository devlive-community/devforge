//! The tokens of a Lua file.

use devforge_classes::{Lexed, Span, Token, TokenKind};

/// Signs of more than a character, the longest first.
const SIGNS: &[&str] = &["...", "..", "::", "==", "~=", "<=", ">=", "//", "<<", ">>"];

fn named(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || !c.is_ascii()
}

/// How long the text is that begins `rest` with `[[` or `[==[`.
fn long(rest: &str) -> Option<usize> {
    let inner = rest.strip_prefix('[')?;
    let level = inner.len() - inner.trim_start_matches('=').len();
    inner[level..].strip_prefix('[')?;
    let end = format!("]{}]", "=".repeat(level));
    Some(rest.find(&end).map_or(rest.len(), |at| at + end.len()))
}

/// How long the string is that begins `rest`; it ends with its line.
fn string(rest: &str, quote: char) -> usize {
    let mut chars = rest.char_indices().skip(1).peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            // `\z` leaves out the space after it, lines too.
            '\\' if chars.next().is_some_and(|(_, c)| c == 'z') => {
                while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
            }
            '\\' => {}
            '\n' => return at,
            _ if c == quote => return at + 1,
            _ => {}
        }
    }
    rest.len()
}

pub fn lex(text: &str) -> Lexed {
    let mut out = Lexed::default();
    let mut at = 0;
    if text.starts_with("#!") {
        at = text.find('\n').unwrap_or(text.len());
        out.comments.push(Span::new(0, at));
    }
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        if c.is_whitespace() {
            at += c.len_utf8();
            continue;
        }
        if let Some(inner) = rest.strip_prefix("--") {
            let line = rest.lines().next().unwrap_or(rest).trim_end().len();
            let end = at + long(inner).map_or(line, |length| length + 2);
            out.comments.push(Span::new(at, end));
            at = end;
            continue;
        }
        let (kind, length) = if matches!(c, '"' | '\'') {
            (TokenKind::Text, string(rest, c))
        } else if let Some(length) = long(rest) {
            (TokenKind::Text, length)
        } else if c.is_ascii_digit()
            || c == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit())
        {
            let mut before = ' ';
            let end = rest.find(|c: char| {
                let exponent = matches!(before, 'e' | 'E' | 'p' | 'P') && matches!(c, '+' | '-');
                before = c;
                !(c.is_ascii_alphanumeric() || c == '.' || exponent)
            });
            let end = end.unwrap_or(rest.len());
            // `1..2` joins two.
            let end = rest[..end].find("..").unwrap_or(end).max(1);
            (TokenKind::Number, end)
        } else if named(c) {
            let end = rest.find(|c| !named(c)).unwrap_or(rest.len());
            (TokenKind::Word, end)
        } else {
            let sign = SIGNS.iter().find(|sign| rest.starts_with(**sign));
            (
                TokenKind::Sign,
                sign.map_or(c.len_utf8(), |sign| sign.len()),
            )
        };
        let span = Span::new(at, at + length);
        out.tokens.push(Token { kind, span });
        at = span.end;
    }
    out
}
