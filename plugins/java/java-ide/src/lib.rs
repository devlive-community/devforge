//! What the editor shows of a Java file from its syntax tree alone: the colors of its tokens,
//! where it folds and which brackets pair up.
//!
//! [`analyze`] answers in the shape of the platform's language structure (byte offsets, every
//! range a `[start, end]`), so a plugin can send it as it is.

mod braces;
mod folding;
mod highlight;

use devforge_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, TextRange};
use serde::Serialize;

pub use braces::pairs;
pub use folding::folds;
pub use highlight::{Highlight, highlights};

/// A range of bytes, sent as `[start, end]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(into = "(u32, u32)")]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl From<Span> for (u32, u32) {
    fn from(span: Span) -> Self {
        (span.start, span.end)
    }
}

impl From<TextRange> for Span {
    fn from(range: TextRange) -> Self {
        Self {
            start: range.start().raw(),
            end: range.end().raw(),
        }
    }
}

/// Two brackets that belong together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Pair {
    pub open: Span,
    pub close: Span,
}

/// The structure of one Java file, as the platform's `analyze` answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Structure {
    pub folds: Vec<Span>,
    pub pairs: Vec<Pair>,
    pub highlights: Vec<Highlight>,
}

/// The structure of the Java source `text`.
pub fn analyze(text: &str) -> Structure {
    let root = devforge_java_parser::parse(text).syntax();
    Structure {
        folds: folds(&root),
        pairs: pairs(&root),
        highlights: highlights(&root),
    }
}

/// Whitespace and comments.
fn is_trivia(kind: SyntaxKind) -> bool {
    use devforge_java_syntax::kinds::{BLOCK_COMMENT, DOC_COMMENT, LINE_COMMENT, WHITESPACE};
    matches!(
        kind,
        WHITESPACE | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT
    )
}

/// The tokens directly under `node`, in order.
fn child_tokens(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> + use<> {
    node.children_with_tokens().filter_map(|e| e.into_token())
}

/// The range of `node` without the comments and whitespace at its ends; `None` when it holds
/// nothing else.
fn trimmed(node: &SyntaxNode) -> Option<TextRange> {
    let tokens = || {
        node.descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| !is_trivia(t.kind()))
    };
    let first = tokens().next()?;
    let last = tokens().last()?;
    Some(TextRange::new(
        first.text_range().start(),
        last.text_range().end(),
    ))
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
