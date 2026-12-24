//! Laying out a JSON file: a member and an item a line, two spaces a level or as set, one
//! space after a colon. A list of plain values written on one line stays on it while it fits,
//! and empty brackets stay together. Comments keep their place at the end of a line or on
//! lines of their own, and up to two empty lines in a row are kept.
//!
//! It only ever changes white space, and checks that it did.

use devforge_json_syntax::kinds::{
    COLON, COMMA, COMMENT, L_BRACK, L_CURLY, R_BRACK, R_CURLY, WHITESPACE,
};
use devforge_syntax::SyntaxKind;

/// The columns a list on one line keeps within.
const WIDTH: usize = 120;
/// The most line breaks in a row: two empty lines.
const MAX_BREAKS: usize = 3;

/// Why a text was not formatted: a message of the JSON plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Declined {
    /// The text has syntax errors.
    SyntaxErrors,
    /// More than white space would have changed: a fault of the formatter.
    Unsafe,
}

impl Declined {
    pub fn key(self) -> &'static str {
        match self {
            Declined::SyntaxErrors => "json.format.syntax-errors",
            Declined::Unsafe => "json.format.unsafe",
        }
    }
}

struct Token<'a> {
    kind: SyntaxKind,
    text: &'a str,
    /// The line breaks before it.
    breaks: usize,
}

/// `text` laid out with `indent` spaces a level.
pub fn format(text: &str, indent: usize) -> Result<String, Declined> {
    if !devforge_json_parser::parse(text).errors.is_empty() {
        return Err(Declined::SyntaxErrors);
    }
    let tokens = tokens(text);
    if tokens.is_empty() {
        return Ok(text.to_string());
    }
    let formatted = print(text, &tokens, indent);
    let after = self::tokens(&formatted);
    let same = tokens.len() == after.len()
        && tokens
            .iter()
            .zip(&after)
            .all(|(a, b)| a.kind == b.kind && a.text == b.text);
    if same {
        Ok(formatted)
    } else {
        Err(Declined::Unsafe)
    }
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let lexed = devforge_json_parser::lex(text);
    let mut breaks = 0;
    let mut tokens = Vec::new();
    for i in 0..lexed.len() {
        let (kind, mut text) = (lexed.kind(i), lexed.token_text(i));
        if kind == WHITESPACE {
            breaks = text.matches('\n').count();
            continue;
        }
        if kind == COMMENT && text.starts_with("//") {
            text = text.trim_end();
        }
        tokens.push(Token { kind, text, breaks });
        breaks = 0;
    }
    tokens
}

fn opens(kind: SyntaxKind) -> bool {
    kind == L_CURLY || kind == L_BRACK
}

fn closes(kind: SyntaxKind) -> bool {
    kind == R_CURLY || kind == R_BRACK
}

/// For each opening bracket, how wide its collection is on one line, when it may stay on one:
/// it is empty, or a list of plain values that was on one.
fn one_line(tokens: &[Token<'_>]) -> Vec<Option<usize>> {
    struct Open {
        at: usize,
        plain: bool,
        width: usize,
    }
    let mut widths = vec![None; tokens.len()];
    let mut open: Vec<Open> = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        if opens(token.kind) {
            if let Some(outer) = open.last_mut() {
                outer.plain = false;
            }
            open.push(Open {
                at,
                plain: true,
                width: 1,
            });
            continue;
        }
        let Some(inner) = open.last_mut() else {
            continue;
        };
        if closes(token.kind) {
            let empty = inner.at + 1 == at;
            let list = token.kind == R_BRACK && inner.plain && token.breaks == 0;
            if empty || list {
                widths[inner.at] = Some(inner.width + 1);
            }
            open.pop();
            continue;
        }
        inner.plain &= token.kind != COMMENT && token.breaks == 0;
        // A comma takes the space after it along.
        inner.width += token.text.chars().count() + usize::from(token.kind == COMMA);
    }
    widths
}

fn print(text: &str, tokens: &[Token<'_>], indent: usize) -> String {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let widths = one_line(tokens);
    let mut out = String::with_capacity(text.len());
    if text.starts_with('\u{feff}') {
        out.push('\u{feff}');
    }
    let mut column = 0;
    // For each open bracket, whether it stays on one line.
    let mut open: Vec<bool> = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let inline = open.last().copied().unwrap_or(false);
        if closes(token.kind) {
            open.pop();
        }
        let previous = at.checked_sub(1).map(|p| &tokens[p]);
        // Line breaks before the token, or the space there.
        let (breaks, space) = match previous {
            None => (0, false),
            Some(p) if p.kind == COMMENT => {
                let must = p.text.starts_with("//") || closes(token.kind);
                (token.breaks.max(usize::from(must)), true)
            }
            Some(_) if token.kind == COMMENT => (token.breaks, true),
            Some(_) if token.kind == COMMA || token.kind == COLON => (0, false),
            Some(p) if p.kind == COLON => (0, true),
            Some(p) if inline => (0, p.kind == COMMA),
            Some(p) if opens(p.kind) || closes(token.kind) => (1, false),
            Some(_) => (token.breaks.max(1), false),
        };
        let edge = closes(token.kind) || previous.is_some_and(|p| opens(p.kind));
        let breaks = breaks.min(if edge { 1 } else { MAX_BREAKS });
        if breaks > 0 {
            for _ in 0..breaks {
                out.push_str(end);
            }
            column = open.len() * indent;
            out.extend(std::iter::repeat_n(' ', column));
        } else if space {
            out.push(' ');
            column += 1;
        }
        if opens(token.kind) {
            open.push(widths[at].is_some_and(|width| width == 2 || column + width <= WIDTH));
        }
        out.push_str(token.text);
        column = match token.text.rfind('\n') {
            Some(last) => token.text[last + 1..].chars().count(),
            None => column + token.text.chars().count(),
        };
    }
    out.push_str(end);
    out
}

#[cfg(test)]
#[path = "format_test.rs"]
mod tests;
