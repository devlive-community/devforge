//! What the editor shows of a `.properties` file, read from its syntax tree: token colors,
//! folds (comment blocks, values continued over lines), the outline (one entry a property),
//! selection ranges and problems (a malformed `\u` escape, a key given twice). All offsets are
//! bytes; ranges go as `[start, end]`.

mod entries;

use std::collections::{BTreeMap, HashSet};

use devforge_properties_parser::unescape;
use devforge_properties_syntax::kinds::{COMMENT, KEY, NEWLINE, PROPERTY, VALUE, WHITESPACE};
use devforge_syntax::{NodeOrToken, SyntaxNode, SyntaxToken, TextRange};
use serde::Serialize;
use serde_json::Value;

pub use entries::{Entry, entries, escape_key, escape_value};

/// The longest value shown next to a key in the outline.
const DETAIL_MAX: usize = 80;

/// A range of bytes, sent as `[start, end]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(into = "(usize, usize)")]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl From<Span> for (usize, usize) {
    fn from(span: Span) -> Self {
        (span.start, span.end)
    }
}

impl From<TextRange> for Span {
    fn from(range: TextRange) -> Self {
        Self {
            start: range.start().into(),
            end: range.end().into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutlineNode {
    pub name: String,
    pub detail: Option<String>,
    pub kind: &'static str,
    pub start: usize,
    pub end: usize,
    pub children: Vec<OutlineNode>,
}

/// Tokens of one style, as `[start, end, start, end, …]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Highlight {
    pub style: &'static str,
    pub spans: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub start: usize,
    pub end: usize,
    pub severity: &'static str,
    pub key: &'static str,
    pub params: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Structure {
    pub folds: Vec<Span>,
    pub outline: Vec<OutlineNode>,
    pub ranges: Vec<Span>,
    pub diagnostics: Vec<Diagnostic>,
    pub highlights: Vec<Highlight>,
}

/// The structure of `text`.
pub fn analyze(text: &str) -> Structure {
    let parse = devforge_properties_parser::parse(text);
    let root = parse.syntax();
    let mut structure = Structure::default();
    let mut styles: BTreeMap<&'static str, Vec<usize>> = BTreeMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    // The comment block being read: its first comment and its last.
    let mut block: Option<(SyntaxToken, SyntaxToken)> = None;
    for element in root.descendants_with_tokens() {
        let token = match element {
            NodeOrToken::Node(node) if node.kind() == PROPERTY => {
                property(&node, &mut structure, &mut seen);
                continue;
            }
            NodeOrToken::Node(_) => continue,
            NodeOrToken::Token(token) => token,
        };
        let style = match token.kind() {
            KEY => Some("property"),
            VALUE => Some("string"),
            COMMENT => Some("comment"),
            _ => None,
        };
        if let Some(style) = style {
            styles.entry(style).or_default().extend(span_of(&token));
        }
        match token.kind() {
            COMMENT => {
                block = match block.take() {
                    Some((first, last)) if adjacent(&last, &token) => Some((first, token.clone())),
                    other => {
                        close_block(other, &mut structure);
                        Some((token.clone(), token.clone()))
                    }
                };
            }
            WHITESPACE | NEWLINE => {}
            _ => close_block(block.take(), &mut structure),
        }
        if token.kind() == VALUE && token.text().contains(['\n', '\r']) {
            structure.folds.push(token.text_range().into());
        }
    }
    close_block(block, &mut structure);
    structure.highlights = styles
        .into_iter()
        .map(|(style, spans)| Highlight { style, spans })
        .collect();
    let mut diagnostics: Vec<Diagnostic> = parse
        .errors
        .iter()
        .filter_map(|error| {
            let token = root.token_at_offset(error.offset).right_biased()?;
            Some(diagnostic(
                token.text_range().into(),
                "error",
                error.code,
                None,
            ))
        })
        .collect();
    diagnostics.append(&mut structure.diagnostics);
    diagnostics.sort_by_key(|d| (d.start, d.end));
    structure.diagnostics = diagnostics;
    structure.ranges.sort_unstable();
    structure.ranges.dedup();
    structure.folds.sort_unstable();
    structure
}

fn span_of(token: &SyntaxToken) -> [usize; 2] {
    let span = Span::from(token.text_range());
    [span.start, span.end]
}

/// Whether comment `next` is on the line right after comment `last`.
fn adjacent(last: &SyntaxToken, next: &SyntaxToken) -> bool {
    let mut breaks = 0;
    let mut token = last.next_token();
    while let Some(current) = token {
        if current == *next {
            return breaks == 1;
        }
        match current.kind() {
            NEWLINE => breaks += 1,
            WHITESPACE => {}
            _ => return false,
        }
        token = current.next_token();
    }
    false
}

/// A block of two comment lines or more folds.
fn close_block(block: Option<(SyntaxToken, SyntaxToken)>, structure: &mut Structure) {
    if let Some((first, last)) = block
        && first != last
    {
        structure.folds.push(Span {
            start: first.text_range().start().into(),
            end: last.text_range().end().into(),
        });
    }
}

fn child(node: &SyntaxNode, kind: devforge_syntax::SyntaxKind) -> Option<SyntaxToken> {
    node.children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|t| t.kind() == kind)
}

fn property(node: &SyntaxNode, structure: &mut Structure, seen: &mut HashSet<String>) {
    let key = child(node, KEY);
    let value = child(node, VALUE);
    let whole = Span::from(node.text_range());
    if whole.start == whole.end {
        return;
    }
    structure.ranges.push(whole);
    for token in key.iter().chain(&value) {
        structure.ranges.push(token.text_range().into());
    }
    let name = key
        .as_ref()
        .map_or_else(String::new, |k| unescape(k.text()));
    let detail = value.as_ref().map(|v| unescape(v.text())).and_then(|v| {
        let line = v.lines().next().unwrap_or("").trim().to_string();
        let short: String = line.chars().take(DETAIL_MAX).collect();
        (!short.is_empty()).then(|| {
            if short.len() < line.len() {
                format!("{short}…")
            } else {
                short
            }
        })
    });
    if let Some(key) = &key
        && !seen.insert(name.clone())
    {
        structure.diagnostics.push(diagnostic(
            key.text_range().into(),
            "warning",
            "properties.duplicate-key",
            Some(name.clone()),
        ));
    }
    structure.outline.push(OutlineNode {
        name,
        detail,
        kind: "property",
        start: whole.start,
        end: whole.end,
        children: Vec::new(),
    });
}

fn diagnostic(
    span: Span,
    severity: &'static str,
    key: &'static str,
    name: Option<String>,
) -> Diagnostic {
    let mut params = BTreeMap::new();
    if let Some(name) = name {
        params.insert("name".to_string(), Value::String(name));
    }
    Diagnostic {
        start: span.start,
        end: span.end,
        severity,
        key,
        params,
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
