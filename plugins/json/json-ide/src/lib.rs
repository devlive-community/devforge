//! What the editor shows of a JSON file, read from its syntax tree: token colors, folds
//! (objects, arrays and comment blocks over several lines), the outline (keys and items, nested
//! as the document nests them), selection ranges and problems: the parser's, a key given twice,
//! comments and a comma before a closing bracket where the file may not have them, and what its
//! schema says is wrong. All offsets are bytes; ranges go as `[start, end]`.
//!
//! [`Document::parse`] reads the file once; [`Document::declared_schema`] says which schema the
//! file names itself (`"$schema"`), so that the caller can find and load one before
//! [`Document::analyze`].

pub mod format;
mod instance;
pub mod place;
mod text;

use std::collections::{BTreeMap, HashSet};

use devforge_json_schema::{SchemaSet, Severity};
use devforge_json_syntax::kinds::{
    ARRAY, COMMA, COMMENT, LITERAL, MEMBER, MEMBER_NAME, NUMBER, OBJECT, R_BRACK, R_CURLY, STRING,
    WHITESPACE, WORD,
};
use devforge_parser_kit::Parse;
use devforge_syntax::{NodeOrToken, SyntaxKind, SyntaxNode, SyntaxToken, TextRange};
use serde::Serialize;
use serde_json::Value;

pub use text::unescape;

/// The most outline nodes sent for one file: a large data file would otherwise send a
/// tree as large as itself.
const OUTLINE_MAX: usize = 5_000;
/// The longest text shown for a value in the outline.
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

/// What a file may hold beyond JSON itself.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Leniency {
    pub comments: bool,
    pub trailing_commas: bool,
}

/// The schema to check a file against: a set of schemas and the URL of the one to use.
#[derive(Debug, Clone, Copy)]
pub struct SchemaRef<'a> {
    pub set: &'a SchemaSet,
    pub url: &'a str,
}

/// A file read once.
#[derive(Debug)]
pub struct Document<'a> {
    text: &'a str,
    parse: Parse,
}

impl<'a> Document<'a> {
    pub fn parse(text: &'a str) -> Self {
        Self {
            text,
            parse: devforge_json_parser::parse(text),
        }
    }

    /// The text of the root object's `"$schema"`, when it is a string, and where it stands.
    pub fn declared_schema(&self) -> Option<(String, Span)> {
        let root = self.parse.syntax();
        let object = root.children().find(|n| n.kind() == OBJECT)?;
        let value = object
            .children()
            .filter(|m| m.kind() == MEMBER)
            .find(|m| member_key(m).as_deref() == Some("$schema"))
            .and_then(|m| member_value(&m))?;
        Some((literal_string(&value)?, value.text_range().into()))
    }

    /// The structure of the file, and the schema documents the check needed but did not
    /// have (none without a schema).
    pub fn analyze(
        &self,
        leniency: Leniency,
        schema: Option<SchemaRef<'_>>,
    ) -> (Structure, Vec<String>) {
        let text = self.text;
        let root = self.parse.syntax();
        let mut structure = Structure::default();
        let mut styles: BTreeMap<&'static str, Vec<usize>> = BTreeMap::new();
        let mut comments: Option<(SyntaxToken, SyntaxToken)> = None;
        for element in root.descendants_with_tokens() {
            let token = match element {
                NodeOrToken::Node(node) => {
                    node_structure(text, &node, &mut structure);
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
                    if !leniency.comments {
                        structure.diagnostics.push(diagnostic(
                            first_line(text, token.text_range().into()),
                            "warning",
                            "json.comment-not-allowed",
                            None,
                        ));
                    }
                    if token.text().starts_with("/*") && token.text().contains('\n') {
                        structure.folds.push(token.text_range().into());
                    }
                    comments = match comments.take() {
                        Some((first, last))
                            if line_comment(&token)
                                && line_comment(&last)
                                && next_line(&last, &token) =>
                        {
                            Some((first, token.clone()))
                        }
                        other => {
                            comment_fold(other, &mut structure);
                            Some((token.clone(), token.clone()))
                        }
                    };
                }
                WHITESPACE => {}
                COMMA if !leniency.trailing_commas && before_close(&token) => {
                    comment_fold(comments.take(), &mut structure);
                    structure.diagnostics.push(diagnostic(
                        token.text_range().into(),
                        "warning",
                        "json.trailing-comma",
                        None,
                    ));
                }
                _ => comment_fold(comments.take(), &mut structure),
            }
        }
        comment_fold(comments, &mut structure);
        let mut budget = OUTLINE_MAX;
        structure.outline = root
            .children()
            .find(|n| matches!(n.kind(), OBJECT | ARRAY))
            .map(|value| children_outline(&value, &mut budget))
            .unwrap_or_default();
        structure.highlights = styles
            .into_iter()
            .map(|(style, spans)| Highlight { style, spans })
            .collect();
        for error in &self.parse.errors {
            let code = match (error.code, error.expected) {
                ("syntax.expected", Some(R_CURLY)) => "json.unclosed-object",
                ("syntax.expected", Some(R_BRACK)) => "json.unclosed-array",
                (code, _) => code,
            };
            let span = error_span(text, &root, error.offset, code);
            structure
                .diagnostics
                .push(diagnostic(span, "error", code, None));
        }
        let mut missing = Vec::new();
        if let Some(schema) = schema
            && let Some(instance) = instance::root(&root)
        {
            let outcome = devforge_json_schema::validate(schema.set, schema.url, &instance);
            for problem in outcome.problems {
                let span = first_line(
                    text,
                    Span {
                        start: problem.span.start,
                        end: problem.span.end,
                    },
                );
                let mut d = diagnostic(span, severity(problem.severity), problem.key, None);
                for (name, value) in problem.params {
                    d.params.insert(name.to_string(), Value::String(value));
                }
                structure.diagnostics.push(d);
            }
            missing = outcome.missing;
        }
        structure.diagnostics.sort_by_key(|d| (d.start, d.end));
        structure.ranges.sort_unstable();
        structure.ranges.dedup();
        structure.folds.sort_unstable();
        structure.folds.dedup();
        (structure, missing)
    }
}

fn severity(severity: Severity) -> &'static str {
    match severity {
        Severity::Warning => "warning",
        Severity::Info => "info",
    }
}

/// Where a parse error is shown: the token it is about, on its first line, or the place it
/// stands when that is between tokens.
fn error_span(
    text: &str,
    root: &SyntaxNode,
    offset: devforge_syntax::TextSize,
    code: &str,
) -> Span {
    let at = usize::from(offset);
    let token = root.token_at_offset(offset).right_biased();
    let between = matches!(
        code,
        "json.comma-expected"
            | "json.colon-expected"
            | "json.unclosed-object"
            | "json.unclosed-array"
    );
    match token {
        Some(t) if !between && t.kind() != WHITESPACE => first_line(text, t.text_range().into()),
        _ => match text[at..].chars().next().filter(|c| !c.is_whitespace()) {
            Some(c) => Span {
                start: at,
                end: at + c.len_utf8(),
            },
            // Between tokens: the last character before.
            None => match text[..at].char_indices().next_back() {
                Some((start, _)) => Span { start, end: at },
                None => Span { start: at, end: at },
            },
        },
    }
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
    let in_name = token.parent().kind() == MEMBER_NAME;
    Some(match token.kind() {
        COMMENT => "comment",
        _ if in_name => "property",
        STRING => "string",
        NUMBER => "number",
        WORD if matches!(token.text(), "true" | "false" | "null") => "keyword",
        _ => return None,
    })
}

fn line_comment(token: &SyntaxToken) -> bool {
    token.text().starts_with("//")
}

/// Whether comment `next` is on the line right after comment `last`.
fn next_line(last: &SyntaxToken, next: &SyntaxToken) -> bool {
    match last.next_token() {
        Some(between) if between == *next => false,
        Some(between) => {
            between.kind() == WHITESPACE
                && between.text().matches('\n').count() == 1
                && between.next_token().as_ref() == Some(next)
        }
        None => false,
    }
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

/// Whether the comma is followed (past trivia) by a closing bracket.
fn before_close(comma: &SyntaxToken) -> bool {
    let mut next = comma.next_token();
    while let Some(token) = next {
        match token.kind() {
            WHITESPACE | COMMENT => next = token.next_token(),
            kind => return kind == R_CURLY || kind == R_BRACK,
        }
    }
    false
}

fn node_structure(text: &str, node: &SyntaxNode, structure: &mut Structure) {
    let span = Span::from(node.text_range());
    if span.start == span.end || node.kind() == SyntaxKind::ERROR {
        return;
    }
    structure.ranges.push(span);
    match node.kind() {
        OBJECT | ARRAY if text[span.start..span.end].contains(['\n', '\r']) => {
            structure.folds.push(span);
            // The inside of the brackets, for selection.
            if let (Some(open), Some(close)) = (node.first_token(), node.last_token())
                && matches!(close.kind(), R_CURLY | R_BRACK)
            {
                structure.ranges.push(Span {
                    start: open.text_range().end().into(),
                    end: close.text_range().start().into(),
                });
            }
        }
        _ => {}
    }
    if node.kind() == OBJECT {
        duplicate_keys(node, structure);
    }
    if matches!(node.kind(), LITERAL | MEMBER_NAME) {
        for token in node
            .children_with_tokens()
            .filter_map(NodeOrToken::into_token)
        {
            if token.kind() == STRING && token.text().len() >= 2 {
                let whole = Span::from(token.text_range());
                structure.ranges.push(Span {
                    start: whole.start + 1,
                    end: whole.end - 1,
                });
            }
        }
    }
}

/// A key given a second time in one object: a warning on each later one.
fn duplicate_keys(object: &SyntaxNode, structure: &mut Structure) {
    let mut seen = HashSet::new();
    for member in object.children().filter(|m| m.kind() == MEMBER) {
        let Some(name) = member.children().find(|n| n.kind() == MEMBER_NAME) else {
            continue;
        };
        let Some(key) = member_key(&member) else {
            continue;
        };
        if !seen.insert(key.clone()) {
            structure.diagnostics.push(diagnostic(
                name.text_range().into(),
                "warning",
                "json.duplicate-key",
                Some(key),
            ));
        }
    }
}

/// The key of a member, unescaped.
pub(crate) fn member_key(member: &SyntaxNode) -> Option<String> {
    let name = member.children().find(|n| n.kind() == MEMBER_NAME)?;
    let token = name.first_token()?;
    Some(match token.kind() {
        STRING => unescape(token.text()),
        _ => token.text().to_string(),
    })
}

/// The value node of a member.
pub(crate) fn member_value(member: &SyntaxNode) -> Option<SyntaxNode> {
    member
        .children()
        .find(|n| matches!(n.kind(), OBJECT | ARRAY | LITERAL))
}

fn literal_string(node: &SyntaxNode) -> Option<String> {
    let token = node.first_token().filter(|_| node.kind() == LITERAL)?;
    (token.kind() == STRING).then(|| unescape(token.text()))
}

/// What the outline shows of a value: the text of a scalar, or its members and items.
fn children_outline(value: &SyntaxNode, budget: &mut usize) -> Vec<OutlineNode> {
    let mut out = Vec::new();
    match value.kind() {
        OBJECT => {
            for member in value.children().filter(|m| m.kind() == MEMBER) {
                if *budget == 0 {
                    break;
                }
                *budget -= 1;
                let range = member.text_range();
                let child = member_value(&member);
                let (detail, children) = value_outline(child.as_ref(), budget);
                out.push(OutlineNode {
                    name: member_key(&member).unwrap_or_default(),
                    detail,
                    kind: "property",
                    start: range.start().into(),
                    end: range.end().into(),
                    children,
                });
            }
        }
        ARRAY => {
            let items = value
                .children()
                .filter(|n| matches!(n.kind(), OBJECT | ARRAY | LITERAL));
            for (index, item) in items.enumerate() {
                if *budget == 0 {
                    break;
                }
                *budget -= 1;
                let range = item.text_range();
                let (detail, children) = value_outline(Some(&item), budget);
                out.push(OutlineNode {
                    name: format!("[{index}]"),
                    detail,
                    kind: "field",
                    start: range.start().into(),
                    end: range.end().into(),
                    children,
                });
            }
        }
        _ => {}
    }
    out
}

fn value_outline(
    value: Option<&SyntaxNode>,
    budget: &mut usize,
) -> (Option<String>, Vec<OutlineNode>) {
    match value {
        Some(node) if node.kind() == LITERAL => {
            let shown = match node.first_token() {
                Some(t) if t.kind() == STRING => unescape(t.text()),
                Some(t) => t.text().to_string(),
                None => String::new(),
            };
            let cut: String = shown.chars().take(DETAIL_MAX).collect();
            let detail = if cut.len() < shown.len() {
                format!("{cut}…")
            } else {
                cut
            };
            (Some(detail), Vec::new())
        }
        Some(node) => (None, children_outline(node, budget)),
        None => (None, Vec::new()),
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
