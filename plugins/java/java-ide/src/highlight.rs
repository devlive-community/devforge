//! The colors of a file's tokens, read from the tree rather than the lexer: words that are
//! keywords only in some places (`var`, `record`, `yield`…) are colored where they act as one,
//! and annotations are told from the `@` of `@interface`.

use devforge_java_syntax::kinds::{
    self, ANNOTATION, AT, BLOCK_COMMENT, CHAR_LITERAL, CLASS_TYPE, DOC_COMMENT, DOUBLE_LITERAL,
    FLOAT_LITERAL, IDENT, INT_LITERAL, LINE_COMMENT, LONG_LITERAL, NAME, QUALIFIED_NAME,
    STRING_LITERAL, TEXT_BLOCK,
};
use devforge_syntax::{SyntaxKind, SyntaxNode, SyntaxToken};
use serde::Serialize;

use crate::is_trivia;

/// The styles, in the order they are sent; the editor's theme colors each.
const STYLES: [&str; 5] = ["keyword", "string", "number", "comment", "annotation"];

/// The ranges of one style, as `[start, end, start, end, …]` in bytes: a long file has tens of
/// thousands of tokens, and a flat list keeps the answer small.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Highlight {
    pub style: &'static str,
    pub spans: Vec<u32>,
}

/// The colored tokens under `root`, by style; styles without tokens are left out.
pub fn highlights(root: &SyntaxNode) -> Vec<Highlight> {
    let mut spans: [Vec<u32>; STYLES.len()] = Default::default();
    for token in root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
    {
        if let Some(style) = style_of(&token) {
            let range = token.text_range();
            spans[style].extend([range.start().raw(), range.end().raw()]);
        }
    }
    STYLES
        .iter()
        .zip(spans)
        .filter(|(_, spans)| !spans.is_empty())
        .map(|(style, spans)| Highlight { style, spans })
        .collect()
}

/// The index in [`STYLES`] of the style of `token`, if it has one.
fn style_of(token: &SyntaxToken) -> Option<usize> {
    let kind = token.kind();
    let style = match kind {
        LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT => "comment",
        STRING_LITERAL | TEXT_BLOCK | CHAR_LITERAL => "string",
        INT_LITERAL | LONG_LITERAL | FLOAT_LITERAL | DOUBLE_LITERAL => "number",
        _ if in_annotation_name(token) => "annotation",
        // The `@` of `@interface`.
        AT => "keyword",
        _ if is_keyword(kind) => "keyword",
        _ if is_var_type(token) => "keyword",
        _ => return None,
    };
    STYLES.iter().position(|s| *s == style)
}

fn is_keyword(kind: SyntaxKind) -> bool {
    kinds::name(kind).is_some_and(|name| name.ends_with("_KW"))
}

/// Whether `token` is `var` as the type of a local variable or lambda parameter: a type that is
/// exactly `var`, which no type may be named. A package named `var` qualifies a type instead.
fn is_var_type(token: &SyntaxToken) -> bool {
    if token.kind() != IDENT || token.text() != "var" {
        return false;
    }
    let name = token.parent();
    let Some(ty) = name
        .parent()
        .filter(|ty| name.kind() == NAME && ty.kind() == CLASS_TYPE)
    else {
        return false;
    };
    ty.children().count() == 1 && ty.parent().is_none_or(|p| p.kind() != CLASS_TYPE)
}

/// Whether `token` is the `@` or the name of an annotation: `'@' QualifiedName`, the name
/// `Name ('.' Name)*`.
fn in_annotation_name(token: &SyntaxToken) -> bool {
    if is_trivia(token.kind()) {
        return false;
    }
    let mut node = token.parent();
    if node.kind() == ANNOTATION {
        return token.kind() == AT;
    }
    if node.kind() == NAME {
        match node.parent() {
            Some(parent) => node = parent,
            None => return false,
        }
    }
    node.kind() == QUALIFIED_NAME && node.parent().is_some_and(|p| p.kind() == ANNOTATION)
}

#[cfg(test)]
#[path = "highlight_test.rs"]
mod tests;
