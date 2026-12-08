//! The structure the IDE asks for (`analyze`), made from a read document: folds, outline, tag
//! pairs, selection ranges and problems, all in byte offsets; ranges go as `[start, end]`.

use std::ops::Range;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::parse::{Document, Element, MarkupKind, parse};

/// The longest text shown next to an element in the outline.
const DETAIL_MAX: usize = 80;
/// Attributes that name an element, shown in the outline when it has no text.
const NAMING_ATTRIBUTES: [&str; 3] = ["id", "name", "key"];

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

impl From<Range<usize>> for Span {
    fn from(range: Range<usize>) -> Self {
        Self {
            start: range.start,
            end: range.end,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Node {
    pub name: String,
    pub detail: Option<String>,
    pub kind: &'static str,
    pub start: usize,
    pub end: usize,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pair {
    pub open: Span,
    pub close: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Diagnostic {
    pub start: usize,
    pub end: usize,
    pub severity: &'static str,
    pub key: &'static str,
    pub params: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Structure {
    pub folds: Vec<Span>,
    pub outline: Vec<Node>,
    pub pairs: Vec<Pair>,
    pub ranges: Vec<Span>,
    pub diagnostics: Vec<Diagnostic>,
}

/// The structure of `text`.
pub fn analyze(text: &str) -> Structure {
    let document = parse(text);
    let mut structure = Structure::default();
    for root in &document.roots {
        add_element(text, root, &mut structure);
    }
    structure.outline = document.roots.iter().map(|e| node(text, e)).collect();
    add_markup(text, &document, &mut structure);
    // Elements and their content often cover the same text: each range is sent once.
    structure.ranges.sort_unstable();
    structure.ranges.dedup();
    structure.diagnostics = document
        .problems
        .iter()
        .map(|problem| {
            let mut params = Map::new();
            if let Some(name) = &problem.name {
                params.insert("name".into(), Value::String(name.clone()));
            }
            // An empty range still shows: it takes the character after it, if there is one.
            let end = if problem.span.is_empty() {
                next_boundary(text, problem.span.start)
            } else {
                problem.span.end
            };
            Diagnostic {
                start: problem.span.start,
                end,
                severity: "error",
                key: problem.key,
                params,
            }
        })
        .collect();
    structure
}

fn next_boundary(text: &str, at: usize) -> usize {
    text[at..].chars().next().map_or(at, |c| at + c.len_utf8())
}

fn spans_lines(text: &str, range: Range<usize>) -> bool {
    text[range].contains('\n')
}

/// `range` without the white space at its ends.
fn trimmed(text: &str, range: Range<usize>) -> Range<usize> {
    let raw = &text[range.clone()];
    let start = range.start + (raw.len() - raw.trim_start().len());
    start..start + raw.trim().len()
}

fn add_element(text: &str, element: &Element, structure: &mut Structure) {
    structure.ranges.push((element.start..element.end).into());
    structure.ranges.push(element.name_span.clone().into());
    for attribute in &element.attributes {
        structure.ranges.push(attribute.span().into());
        if let Some(value) = &attribute.value_span {
            structure.ranges.push(value.clone().into());
            if value.len() >= 2 {
                structure
                    .ranges
                    .push((value.start + 1..value.end - 1).into());
            }
        }
    }
    let content_end = element.close.as_ref().map_or(element.end, |c| c.span.start);
    if !element.self_closing && element.open_end < content_end {
        let content = element.open_end..content_end;
        structure.ranges.push(content.clone().into());
        let inner = trimmed(text, content);
        if !inner.is_empty() {
            structure.ranges.push(inner.into());
        }
    }
    if let Some(close) = &element.close {
        structure.pairs.push(Pair {
            open: element.name_span.clone().into(),
            close: close.name_span.clone().into(),
        });
        // Folded, the start tag stays and the end tag follows it: `<a>…</a>`.
        if spans_lines(text, element.start..close.span.start) {
            structure
                .folds
                .push((element.start..close.span.start).into());
        }
    } else if !element.self_closing && spans_lines(text, element.start..element.end) {
        structure.folds.push((element.start..element.end).into());
    }
    for child in &element.children {
        add_element(text, child, structure);
    }
}

fn add_markup(text: &str, document: &Document, structure: &mut Structure) {
    for markup in &document.markup {
        structure.ranges.push(markup.span.clone().into());
        if !markup.inner.is_empty() {
            structure.ranges.push(markup.inner.clone().into());
        }
        let foldable = matches!(markup.kind, MarkupKind::Comment | MarkupKind::Cdata)
            || (markup.kind == MarkupKind::Doctype && text[markup.span.clone()].contains('['));
        if foldable && spans_lines(text, markup.span.clone()) {
            structure.folds.push(markup.span.clone().into());
        }
    }
}

/// What the outline shows next to an element: its text when that is short and on one line, else
/// an attribute that names it.
fn detail(text: &str, element: &Element) -> Option<String> {
    if let Some(range) = &element.text {
        let content = &text[range.clone()];
        if !content.contains('\n') && content.chars().count() <= DETAIL_MAX {
            return Some(content.to_string());
        }
    }
    NAMING_ATTRIBUTES.iter().find_map(|wanted| {
        element
            .attributes
            .iter()
            .find(|a| a.name == *wanted)
            .and_then(|a| a.value_span.clone())
            .filter(|v| v.len() >= 2)
            .map(|v| format!("{}={}", wanted, &text[v]))
    })
}

fn node(text: &str, element: &Element) -> Node {
    Node {
        name: element.name.clone(),
        detail: detail(text, element),
        kind: "element",
        start: element.start,
        end: element.end,
        children: element.children.iter().map(|c| node(text, c)).collect(),
    }
}

#[cfg(test)]
#[path = "structure_test.rs"]
mod tests;
