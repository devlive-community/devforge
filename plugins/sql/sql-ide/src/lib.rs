//! What the editor shows and offers in a SQL script, read from its syntax tree.
//!
//! - [`analyze`]: token colors, folds, the outline (what the script creates), selection ranges
//!   and problems (strings, comments and brackets not closed, a column given twice).
//! - [`complete`], [`define`] and [`hover`]: tables and columns, from the scripts of the
//!   project that create them (see [`Catalog`]).
//! - [`symbol`] and [`usages`]: everywhere a table, column or alias is named.
//! - [`format`]: the script laid out anew.
//!
//! A database's own tables serve as well ([`Catalog::of_database`]); [`tables_named`] says whose
//! columns are worth reading first.
//!
//! All offsets are bytes; ranges go as `[start, end]`.

mod complete;
mod format;
mod navigate;
mod schema;
mod scope;
mod usages;
mod words;

use std::collections::BTreeMap;

pub use complete::{Item, complete, tables_named};
pub use devforge_sql_parser::Dialect;
pub use format::{Case, Style, format};
pub use navigate::{Target, define, hover};
pub use schema::{Catalog, Column, Named, Script, Table, TableKind};
pub use usages::{Symbol, Usage, is_called, mentions, renamed, symbol, usages, words};

use devforge_sql_parser::parse;
use devforge_sql_syntax::kinds::{
    ALIAS, ALTER_TABLE, COLUMN_DEF, COMMAND, COMMENT, CREATE_OBJECT, CREATE_TABLE, CTE, DATA,
    DATA_TYPE, L_PAREN, NAME, NUMBER, PARENS, QUOTED_NAME, R_PAREN, STRING, SUBQUERY, TABLE_BODY,
    TABLE_REF, VARIABLE, WORD,
};
use devforge_sql_syntax::{SyntaxNode, SyntaxToken};
use devforge_syntax::{NodeOrToken, TextRange};
use serde::Serialize;
use serde_json::Value;

use crate::schema::{child, creates, joined, parts, unquoted};

/// The most entries of an outline.
const OUTLINE_MAX: usize = 5000;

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

/// The structure of `text`, written for `dialect`, or for what it looks like.
pub fn analyze(text: &str, dialect: Option<Dialect>) -> Structure {
    let parse = parse(text, dialect.unwrap_or_else(|| Dialect::detect(text)));
    let root = parse.syntax();
    let mut structure = Structure::default();
    let mut styles: BTreeMap<&'static str, Vec<usize>> = BTreeMap::new();
    for element in root.descendants_with_tokens() {
        match element {
            NodeOrToken::Node(node) => visit(&node, &mut structure),
            NodeOrToken::Token(token) => {
                if token.kind() == COMMENT && token.text().contains('\n') {
                    structure.folds.push(token.text_range().into());
                }
                if let Some(style) = style(&token) {
                    let span = Span::from(token.text_range());
                    styles
                        .entry(style)
                        .or_default()
                        .extend([span.start, span.end]);
                }
            }
        }
    }
    structure.highlights = styles
        .into_iter()
        .map(|(style, spans)| Highlight { style, spans })
        .collect();
    for error in &parse.errors {
        // A bracket not closed is shown where it opens.
        if error.code == "syntax.expected" {
            continue;
        }
        if let Some(token) = root.token_at_offset(error.offset).right_biased() {
            structure
                .diagnostics
                .push(problem(token.text_range(), "error", error.code, None));
        }
    }
    structure.outline = outline(&root);
    structure.diagnostics.sort_by_key(|d| (d.start, d.end));
    structure.ranges.sort_unstable();
    structure.ranges.dedup();
    structure.folds.sort_unstable();
    structure.folds.dedup();
    structure
}

fn problem(
    range: TextRange,
    severity: &'static str,
    key: &'static str,
    name: Option<&str>,
) -> Diagnostic {
    let span = Span::from(range);
    Diagnostic {
        start: span.start,
        end: span.end,
        severity,
        key,
        params: name
            .map(|name| ("name".to_string(), Value::String(name.to_string())))
            .into_iter()
            .collect(),
    }
}

/// The first and last token of `node` that are not white space or comments.
fn edges(node: &SyntaxNode) -> Option<Span> {
    let mut tokens = node
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|t| t.kind() != COMMENT && !t.text().trim().is_empty());
    let first = tokens.next()?;
    let last = tokens.last().unwrap_or_else(|| first.clone());
    Some(Span {
        start: first.text_range().start().into(),
        end: last.text_range().end().into(),
    })
}

/// The folds, ranges and problems of one node.
fn visit(node: &SyntaxNode, structure: &mut Structure) {
    let statement = node.parent().is_some_and(|p| p.parent().is_none());
    let grouped = matches!(node.kind(), PARENS | SUBQUERY | TABLE_BODY);
    if !statement && !grouped && node.kind() != COLUMN_DEF && node.kind() != NAME {
        return;
    }
    let Some(span) = edges(node) else {
        return;
    };
    structure.ranges.push(span);
    if (statement || grouped) && node.text().to_string().trim().contains('\n') {
        structure.folds.push(span);
    }
    if !grouped {
        return;
    }
    let bracket = |kind| {
        node.children_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .find(|t| t.kind() == kind)
    };
    match (bracket(L_PAREN), bracket(R_PAREN)) {
        (Some(open), None) => structure.diagnostics.push(problem(
            open.text_range(),
            "error",
            "sql.unclosed-parenthesis",
            None,
        )),
        (Some(open), Some(close)) => {
            let inner = Span {
                start: open.text_range().end().into(),
                end: close.text_range().start().into(),
            };
            if inner.start < inner.end {
                structure.ranges.push(inner);
            }
        }
        _ => {}
    }
    if node.kind() == TABLE_BODY {
        let mut seen: Vec<String> = Vec::new();
        for column in node.children().filter(|c| c.kind() == COLUMN_DEF) {
            let Some(token) = child(&column, NAME).and_then(|n| parts(&n).pop()) else {
                continue;
            };
            let name = unquoted(token.text());
            let folded = name.to_lowercase();
            if seen.contains(&folded) {
                structure.diagnostics.push(problem(
                    token.text_range(),
                    "warning",
                    "sql.duplicate-column",
                    Some(&name),
                ));
            }
            seen.push(folded);
        }
    }
}

/// What `token` is colored as.
fn style(token: &SyntaxToken) -> Option<&'static str> {
    match token.kind() {
        COMMENT | DATA => Some("comment"),
        STRING => Some("string"),
        NUMBER => Some("number"),
        VARIABLE | COMMAND => Some("annotation"),
        WORD | QUOTED_NAME => name_style(token),
        _ => None,
    }
}

fn name_style(token: &SyntaxToken) -> Option<&'static str> {
    let node = token.parent();
    let keyword = || (token.kind() == WORD && words::is_keyword(token.text())).then_some("keyword");
    match node.kind() {
        DATA_TYPE => return Some("type"),
        NAME => {}
        _ => return keyword(),
    }
    let around = node.parent().map(|p| p.kind());
    let last = parts(&node).last() == Some(token);
    match around {
        Some(COLUMN_DEF) => return Some("property"),
        // The first name of the node, not one among a table's options.
        Some(TABLE_REF | CREATE_TABLE | CTE)
            if last && node.parent().and_then(|p| child(&p, NAME)) == Some(node.clone()) =>
        {
            return Some("class");
        }
        Some(ALIAS) => return None,
        _ => {}
    }
    let mut after = node.last_token()?.next_token();
    while after.as_ref().is_some_and(|t| t.text().trim().is_empty()) {
        after = after?.next_token();
    }
    if last && after.is_some_and(|t| t.kind() == L_PAREN) && token.kind() == WORD {
        return keyword().or(Some("function"));
    }
    (parts(&node).len() == 1).then(keyword).flatten()
}

/// What the script creates: tables with their columns, views, indexes, routines.
fn outline(root: &SyntaxNode) -> Vec<OutlineNode> {
    let mut left = OUTLINE_MAX;
    let mut nodes = Vec::new();
    for node in root.children() {
        if left == 0 {
            break;
        }
        let (kind, name) = match node.kind() {
            CREATE_TABLE => ("class", child(&node, NAME)),
            CREATE_OBJECT => (
                match creates(&node).as_deref() {
                    Some("VIEW") => "interface",
                    Some("FUNCTION" | "PROCEDURE" | "TRIGGER" | "EVENT") => "function",
                    Some("SCHEMA" | "DATABASE" | "PACKAGE") => "package",
                    Some("TYPE" | "DOMAIN") => "enum",
                    _ => "constant",
                },
                child(&node, NAME),
            ),
            ALTER_TABLE if node.descendants().any(|n| n.kind() == COLUMN_DEF) => (
                "class",
                child(&node, TABLE_REF).and_then(|t| child(&t, NAME)),
            ),
            _ => continue,
        };
        let (Some(name), Some(span)) = (name, edges(&node)) else {
            continue;
        };
        left -= 1;
        let detail = match node.kind() {
            CREATE_TABLE => None,
            ALTER_TABLE => Some("ALTER".to_string()),
            _ => creates(&node),
        };
        let mut children = Vec::new();
        let body = child(&node, TABLE_BODY);
        for column in [Some(node.clone()), body]
            .into_iter()
            .flatten()
            .flat_map(|n| n.children())
            .filter(|c| c.kind() == COLUMN_DEF)
            .take(left)
        {
            let (Some(name), Some(span)) = (child(&column, NAME), edges(&column)) else {
                continue;
            };
            children.push(OutlineNode {
                name: parts(&name)
                    .last()
                    .map_or_else(String::new, |t| unquoted(t.text())),
                detail: child(&column, DATA_TYPE).map(|ty| joined(&ty)),
                kind: "field",
                start: span.start,
                end: span.end,
                children: Vec::new(),
            });
        }
        left -= children.len();
        let name: Vec<String> = parts(&name).iter().map(|t| unquoted(t.text())).collect();
        nodes.push(OutlineNode {
            name: name.join("."),
            detail,
            kind,
            start: span.start,
            end: span.end,
            children,
        });
    }
    nodes
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
