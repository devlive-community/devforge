//! What the editor shows of a YAML file, read from its syntax tree: token colors, folds
//! (entries, items and collections over several lines, block scalars, comment blocks), the
//! outline (keys and items, nested as the document nests them), selection ranges and problems
//! (the parser's, a key given twice in a mapping, an alias to no anchor). All offsets are
//! bytes; ranges go as `[start, end]`.

use std::collections::{BTreeMap, HashSet};

use devforge_syntax::{NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken, TextRange};
use devforge_yaml_syntax::kinds::{
    ALIAS, ALIAS_NODE, ANCHOR, BLOCK_MAPPING, BLOCK_SCALAR, BLOCK_SEQUENCE, COLON, COMMENT,
    DIRECTIVE, DOC_END, DOC_START, DOCUMENT, DOUBLE_QUOTED, FLOW_MAPPING, FLOW_PAIR, FLOW_SEQUENCE,
    MAPPING_ENTRY, PLAIN, SCALAR, SEQUENCE_ITEM, SINGLE_QUOTED, TAG, WHITESPACE,
};
use serde::Serialize;
use serde_json::Value;

pub use crate::injection::{Injection, Injector};

pub mod format;
mod injection;
mod instance;
pub mod place;

/// The longest text shown for a value in the outline.
const DETAIL_MAX: usize = 80;
/// The longest text naming a sequence item in the outline.
const ITEM_MAX: usize = 40;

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
    /// Pieces of other languages, where injectors ask for them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub injections: Vec<Injection>,
}

/// The structure of `text`.
pub fn analyze(text: &str) -> Structure {
    analyze_with(text, &[])
}

/// The structure of `text`, with the pieces of other languages `injectors` ask for.
pub fn analyze_with(text: &str, injectors: &[Injector]) -> Structure {
    let parse = devforge_yaml_parser::parse(text);
    let root = parse.syntax();
    let mut structure = Structure::default();
    let mut styles: BTreeMap<&'static str, Vec<usize>> = BTreeMap::new();
    let mut comments: Option<(SyntaxToken, SyntaxToken)> = None;
    let mut anchors: HashSet<String> = HashSet::new();
    for element in root.descendants_with_tokens() {
        let token = match element {
            NodeOrToken::Node(node) => {
                node_structure(text, &node, &mut structure);
                if node.kind() == DOCUMENT {
                    anchors.clear();
                }
                continue;
            }
            NodeOrToken::Token(token) => token,
        };
        if let Some(style) = style(&token) {
            let span = Span::from(token.text_range());
            styles
                .entry(style)
                .or_default()
                .extend([span.start, span.end]);
        }
        match token.kind() {
            COMMENT => {
                comments = match comments.take() {
                    Some((first, last)) if next_line(&last, &token) => Some((first, token.clone())),
                    other => {
                        comment_fold(other, &mut structure);
                        Some((token.clone(), token.clone()))
                    }
                };
            }
            WHITESPACE => {}
            _ => comment_fold(comments.take(), &mut structure),
        }
        match token.kind() {
            ANCHOR => {
                anchors.insert(token.text()[1..].to_string());
            }
            ALIAS if !anchors.contains(&token.text()[1..]) => {
                structure.diagnostics.push(diagnostic(
                    token.text_range().into(),
                    "error",
                    "yaml.unknown-anchor",
                    Some(token.text()[1..].to_string()),
                ));
            }
            BLOCK_SCALAR if token.text().contains(['\n', '\r']) => {
                structure.folds.push(token.text_range().into());
            }
            _ => {}
        }
    }
    comment_fold(comments, &mut structure);
    structure.outline = root
        .children()
        .filter(|d| d.kind() == DOCUMENT)
        .collect::<Vec<_>>()
        .iter()
        .flat_map(|document| document_outline(document, root.children().count() > 1))
        .collect();
    structure.highlights = styles
        .into_iter()
        .map(|(style, spans)| Highlight { style, spans })
        .collect();
    for error in &parse.errors {
        let token = root.token_at_offset(error.offset).right_biased();
        let span = match &token {
            // A string without its closing quote: the part on its first line.
            Some(t) if error.code == "yaml.unterminated-string" => Span::from(t.text_range()),
            Some(t) if error.code != "yaml.unclosed-flow" && t.kind() != WHITESPACE => {
                Span::from(t.text_range())
            }
            _ => {
                let at = usize::from(error.offset);
                let end = text[at..].chars().next().map_or(at, |c| at + c.len_utf8());
                Span { start: at, end }
            }
        };
        let span = first_line(text, span);
        structure
            .diagnostics
            .push(diagnostic(span, "error", error.code, None));
    }
    structure.injections = injection::injections(text, &root, injectors);
    structure.diagnostics.sort_by_key(|d| (d.start, d.end));
    structure.ranges.sort_unstable();
    structure.ranges.dedup();
    structure.folds.sort_unstable();
    structure.folds.dedup();
    structure
}

/// `span` cut at its first line break.
fn first_line(text: &str, span: Span) -> Span {
    let end = text[span.start..span.end]
        .find(['\n', '\r'])
        .map_or(span.end, |at| span.start + at);
    Span {
        start: span.start,
        end,
    }
}

fn style(token: &SyntaxToken) -> Option<&'static str> {
    Some(match token.kind() {
        COMMENT => "comment",
        ANCHOR | ALIAS => "annotation",
        TAG => "type",
        DIRECTIVE | DOC_START | DOC_END => "keyword",
        PLAIN | SINGLE_QUOTED | DOUBLE_QUOTED | BLOCK_SCALAR => {
            let scalar = token.parent();
            if is_key(&scalar) {
                "property"
            } else if token.kind() == PLAIN {
                plain_style(token.text())
            } else {
                "string"
            }
        }
        _ => return None,
    })
}

/// The values of the file's documents, for a schema to check.
pub fn documents(text: &str) -> Vec<devforge_json_schema::Instance> {
    instance::documents(&devforge_yaml_parser::parse(text).syntax())
}

/// Whether `text`, written as a plain scalar, is read as that text anywhere in a file.
pub fn is_plain_text(text: &str) -> bool {
    let begins = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '/' | '$' | '(' | '^');
    text.starts_with(begins)
        && plain_style(text) == "string"
        && !text.ends_with([':', ' '])
        && !text.contains(": ")
        && !text.contains(" #")
        && !text.contains([',', '[', ']', '{', '}', '\n', '\r', '\t'])
}

/// What a plain scalar is, as YAML's core schema reads it.
fn plain_style(text: &str) -> &'static str {
    match text {
        "true" | "True" | "TRUE" | "false" | "False" | "FALSE" | "null" | "Null" | "NULL" | "~" => {
            "keyword"
        }
        _ if is_number(text) => "number",
        _ => "string",
    }
}

fn is_number(text: &str) -> bool {
    let body = text.strip_prefix(['-', '+']).unwrap_or(text);
    if let Some(hex) = body.strip_prefix("0x") {
        return !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit());
    }
    if let Some(octal) = body.strip_prefix("0o") {
        return !octal.is_empty() && octal.chars().all(|c| ('0'..='7').contains(&c));
    }
    if matches!(body, ".inf" | ".Inf" | ".INF") || matches!(text, ".nan" | ".NaN" | ".NAN") {
        return true;
    }
    let mut digits = false;
    let mut chars = body.chars().peekable();
    while chars.peek().is_some_and(char::is_ascii_digit) {
        chars.next();
        digits = true;
    }
    if chars.peek() == Some(&'.') {
        chars.next();
        while chars.peek().is_some_and(char::is_ascii_digit) {
            chars.next();
            digits = true;
        }
    }
    if digits && matches!(chars.peek(), Some('e' | 'E')) {
        chars.next();
        if matches!(chars.peek(), Some('+' | '-')) {
            chars.next();
        }
        let mut exponent = false;
        while chars.peek().is_some_and(char::is_ascii_digit) {
            chars.next();
            exponent = true;
        }
        return exponent && chars.next().is_none();
    }
    digits && chars.next().is_none()
}

/// Whether `node` is the key of a mapping entry or flow pair: a node before the `:`.
fn is_key(node: &SyntaxNode) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    if !matches!(parent.kind(), MAPPING_ENTRY | FLOW_PAIR) {
        return false;
    }
    let mut next = node.next_sibling_or_token();
    while let Some(element) = next {
        if element.kind() == COLON {
            return true;
        }
        next = element.next_sibling_or_token();
    }
    // An entry without its `:` is all key.
    !parent.children_with_tokens().any(|e| e.kind() == COLON)
}

/// Whether comment `next` is on the line right after comment `last`.
fn next_line(last: &SyntaxToken, next: &SyntaxToken) -> bool {
    let mut token = last.next_token();
    while let Some(current) = token {
        if current == *next {
            return true;
        }
        if current.kind() != WHITESPACE || current.text().matches('\n').count() > 1 {
            return false;
        }
        token = current.next_token();
    }
    false
}

fn comment_fold(block: Option<(SyntaxToken, SyntaxToken)>, structure: &mut Structure) {
    if let Some((first, last)) = block
        && first != last
    {
        structure.folds.push(Span {
            start: first.text_range().start().into(),
            end: last.text_range().end().into(),
        });
    }
}

fn node_structure(text: &str, node: &SyntaxNode, structure: &mut Structure) {
    let span = Span::from(node.text_range());
    if span.start == span.end || node.kind() == SyntaxKind::ERROR {
        return;
    }
    structure.ranges.push(span);
    let multiline = text[span.start..span.end].contains(['\n', '\r']);
    match node.kind() {
        MAPPING_ENTRY | SEQUENCE_ITEM | FLOW_SEQUENCE | FLOW_MAPPING if multiline => {
            structure.folds.push(span);
        }
        BLOCK_MAPPING | FLOW_MAPPING => duplicate_keys(node, structure),
        SCALAR => {
            // A quoted scalar's text without its quotes.
            for token in tokens(node) {
                if matches!(token.kind(), SINGLE_QUOTED | DOUBLE_QUOTED) && token.text().len() >= 2
                {
                    let whole = Span::from(token.text_range());
                    structure.ranges.push(Span {
                        start: whole.start + 1,
                        end: whole.end - 1,
                    });
                }
            }
        }
        _ => {}
    }
}

/// A key given a second time in one mapping: a warning on each later one.
fn duplicate_keys(mapping: &SyntaxNode, structure: &mut Structure) {
    let mut seen = HashSet::new();
    for entry in mapping
        .children()
        .filter(|c| matches!(c.kind(), MAPPING_ENTRY | FLOW_PAIR))
    {
        let Some(key) = key_and_value(&entry).0 else {
            continue;
        };
        if key.kind() != SCALAR {
            continue;
        }
        let Some(name) = scalar_text(&key) else {
            continue;
        };
        if !seen.insert(name.clone()) {
            let range = tokens(&key)
                .filter(|t| !matches!(t.kind(), ANCHOR | TAG))
                .map(|t| Span::from(t.text_range()))
                .reduce(|a, b| Span {
                    start: a.start,
                    end: b.end,
                })
                .unwrap_or_else(|| key.text_range().into());
            structure.diagnostics.push(diagnostic(
                range,
                "warning",
                "yaml.duplicate-key",
                Some(name),
            ));
        }
    }
}

fn tokens(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> {
    node.children_with_tokens()
        .filter_map(NodeOrToken::into_token)
}

/// The text a scalar stands for, near enough to show: plain lines joined with spaces, quotes
/// taken off; none for a block scalar or an empty one.
fn scalar_text(node: &SyntaxNode) -> Option<String> {
    let mut parts = Vec::new();
    for token in tokens(node) {
        match token.kind() {
            PLAIN => parts.push(token.text().to_string()),
            SINGLE_QUOTED => {
                let inner = token.text().trim_start_matches('\'').trim_end_matches('\'');
                parts.push(inner.replace("''", "'"));
            }
            DOUBLE_QUOTED => {
                parts.push(
                    token
                        .text()
                        .trim_start_matches('"')
                        .trim_end_matches('"')
                        .to_string(),
                );
            }
            BLOCK_SCALAR => return None,
            _ => {}
        }
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn short(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    let cut: String = line.chars().take(max).collect();
    if cut.len() < line.len() || text.contains('\n') {
        format!("{cut}…")
    } else {
        cut
    }
}

/// The value nodes of a document, with their anchors.
fn content(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().find(|c| {
        matches!(
            c.kind(),
            BLOCK_MAPPING | BLOCK_SEQUENCE | FLOW_MAPPING | FLOW_SEQUENCE | SCALAR | ALIAS_NODE
        )
    })
}

fn document_outline(document: &SyntaxNode, several: bool) -> Vec<OutlineNode> {
    let children = content(document).map_or_else(Vec::new, |value| collection_outline(&value));
    if !several {
        return children;
    }
    let range = document.text_range();
    vec![OutlineNode {
        name: "---".to_string(),
        detail: None,
        kind: "module",
        start: range.start().into(),
        end: range.end().into(),
        children,
    }]
}

/// The outline of a collection's entries or items.
fn collection_outline(collection: &SyntaxNode) -> Vec<OutlineNode> {
    let mut out = Vec::new();
    match collection.kind() {
        BLOCK_MAPPING | FLOW_MAPPING => {
            for entry in collection
                .children()
                .filter(|c| matches!(c.kind(), MAPPING_ENTRY | FLOW_PAIR))
            {
                out.push(entry_outline(&entry));
            }
        }
        BLOCK_SEQUENCE | FLOW_SEQUENCE => {
            let items: Vec<SyntaxNode> = match collection.kind() {
                BLOCK_SEQUENCE => collection
                    .children()
                    .filter(|c| c.kind() == SEQUENCE_ITEM)
                    .collect(),
                _ => collection.children().collect(),
            };
            for (index, item) in items.iter().enumerate() {
                out.push(item_outline(item, index));
            }
        }
        _ => {}
    }
    out
}

/// The key and value of an entry or pair.
fn key_and_value(entry: &SyntaxNode) -> (Option<SyntaxNode>, Option<SyntaxNode>) {
    let mut key = None;
    let mut value = None;
    let mut after_colon = false;
    for element in entry.children_with_tokens() {
        match element {
            NodeOrToken::Token(token) if token.kind() == COLON => after_colon = true,
            NodeOrToken::Node(node) if after_colon => value = Some(node),
            NodeOrToken::Node(node) => key = Some(node),
            NodeOrToken::Token(_) => {}
        }
    }
    (key, value)
}

fn entry_outline(entry: &SyntaxNode) -> OutlineNode {
    let (key, value) = key_and_value(entry);
    let name = key.as_ref().and_then(scalar_text).unwrap_or_default();
    let (detail, children) = value_outline(value.as_ref());
    let range = entry.text_range();
    OutlineNode {
        name,
        detail,
        kind: "property",
        start: range.start().into(),
        end: range.end().into(),
        children,
    }
}

fn item_outline(item: &SyntaxNode, index: usize) -> OutlineNode {
    let value = if item.kind() == SEQUENCE_ITEM {
        item.children().next()
    } else {
        Some(item.clone())
    };
    let (detail, children) = value_outline(value.as_ref());
    // An item is named by its text, or by its first entry.
    let name = match &value {
        Some(v) if v.kind() == SCALAR => scalar_text(v).map(|t| short(&t, ITEM_MAX)),
        Some(v) if matches!(v.kind(), BLOCK_MAPPING | FLOW_MAPPING) => {
            children.first().map(|first| {
                let entry = match &first.detail {
                    Some(detail) => format!("{}: {detail}", first.name),
                    None => first.name.clone(),
                };
                short(&entry, ITEM_MAX)
            })
        }
        _ => None,
    }
    .unwrap_or_else(|| format!("[{index}]"));
    let detail = if value.as_ref().is_some_and(|v| v.kind() == SCALAR) {
        None
    } else {
        detail
    };
    let range = item.text_range();
    OutlineNode {
        name,
        detail,
        kind: "field",
        start: range.start().into(),
        end: range.end().into(),
        children,
    }
}

/// What the outline shows of a value: its text when it is a scalar or an alias, or its
/// entries and items.
fn value_outline(value: Option<&SyntaxNode>) -> (Option<String>, Vec<OutlineNode>) {
    let Some(value) = value else {
        return (None, Vec::new());
    };
    match value.kind() {
        SCALAR => (
            scalar_text(value).map(|t| short(&t, DETAIL_MAX)),
            Vec::new(),
        ),
        ALIAS_NODE => (Some(value.text().trim().to_string()), Vec::new()),
        _ => (None, collection_outline(value)),
    }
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
