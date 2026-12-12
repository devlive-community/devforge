//! The syntax errors of a Java file as the editor shows them: a message key of the Java plugin,
//! its parameters, and the range it covers.
//!
//! A lexer problem covers its token; a problem where the parser skipped text covers what it
//! skipped; anything else (a missing `;`) is a point where the parser stood, right after the
//! last token it read.

use std::collections::BTreeMap;

use devforge_java_syntax::kinds::{self, IDENT};
use devforge_parser_kit::SyntaxError;
use devforge_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, TextRange, TextSize};
use serde::Serialize;

use crate::{is_trivia, trimmed};

/// One problem, offsets in bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub start: u32,
    pub end: u32,
    pub severity: &'static str,
    /// A message of the Java plugin's `locales`.
    pub key: &'static str,
    pub params: BTreeMap<&'static str, String>,
}

/// The diagnostics for `errors`, the problems the parse of the file under `root` found; each
/// once, in the order of the text.
pub fn diagnostics(root: &SyntaxNode, errors: &[SyntaxError]) -> Vec<Diagnostic> {
    let mut list: Vec<Diagnostic> = errors
        .iter()
        .map(|error| {
            let (key, params) = message(error);
            let range = range_of(root, error);
            Diagnostic {
                start: range.start().raw(),
                end: range.end().raw(),
                severity: "error",
                key,
                params,
            }
        })
        .collect();
    list.sort_by(|a, b| (a.start, a.end, a.key).cmp(&(b.start, b.end, b.key)));
    list.dedup();
    list
}

/// The message of `error`: its code, or for a missing token one that names it.
fn message(error: &SyntaxError) -> (&'static str, BTreeMap<&'static str, String>) {
    let mut params = BTreeMap::new();
    let key = match error.expected {
        Some(IDENT) => "java.parse.expected-name",
        Some(kind) => {
            params.insert("token", token_name(kind));
            error.code
        }
        None => error.code,
    };
    (key, params)
}

/// How a message names a token of `kind`: its text, or its kind in words.
fn token_name(kind: SyntaxKind) -> String {
    kinds::text(kind).map_or_else(
        || {
            kinds::name(kind)
                .unwrap_or("token")
                .to_lowercase()
                .replace('_', " ")
        },
        str::to_string,
    )
}

fn range_of(root: &SyntaxNode, error: &SyntaxError) -> TextRange {
    let point = TextRange::empty(error.offset);
    if error.offset >= root.text_range().end() {
        return point;
    }
    let at = root.token_at_offset(error.offset).right_biased();
    if error.code.starts_with("java.lex.") {
        // The token the lexer found wrong, a comment perhaps.
        return at
            .filter(|t| t.text_range().start() == error.offset)
            .map_or(point, |t| t.text_range());
    }
    let Some(token) = at.and_then(|t| next_real(t, error.offset)) else {
        return point;
    };
    // The text the parser skipped there, in an error node starting with the token.
    let start = token.text_range().start();
    token
        .parent()
        .ancestors()
        .take_while(|node| trimmed(node).is_some_and(|r| r.start() == start))
        .filter(|node| node.kind() == SyntaxKind::ERROR)
        .last()
        .and_then(|node| trimmed(&node))
        .unwrap_or(point)
}

/// `token` or the first token after it that starts at `offset` or later and is not a comment
/// or whitespace.
fn next_real(mut token: SyntaxToken, offset: TextSize) -> Option<SyntaxToken> {
    while is_trivia(token.kind()) || token.text_range().start() < offset {
        token = token.next_token()?;
    }
    Some(token)
}

#[cfg(test)]
#[path = "diagnostics_test.rs"]
mod tests;
