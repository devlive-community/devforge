//! The answer to `analyze`: what the editor shows of a file.

use std::collections::BTreeMap;

use devforge_json_schema::Span;
use serde::Serialize;
use serde_json::{Map, Value as Json};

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

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Diagnostic {
    pub start: usize,
    pub end: usize,
    pub severity: &'static str,
    pub key: &'static str,
    pub params: Map<String, Json>,
}

/// A start and an end.
pub type Range = [usize; 2];

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Structure {
    pub folds: Vec<Range>,
    pub outline: Vec<OutlineNode>,
    pub ranges: Vec<Range>,
    pub diagnostics: Vec<Diagnostic>,
    pub highlights: Vec<Highlight>,
}

/// `spans` without empty ones and doubles, in order.
pub fn ranges(mut spans: Vec<Span>) -> Vec<Range> {
    spans.retain(|span| span.start < span.end);
    spans.sort_unstable();
    spans.dedup();
    spans
        .into_iter()
        .map(|span| [span.start, span.end])
        .collect()
}

/// The styles of `tokens`, each with its places.
pub fn highlights(mut tokens: Vec<(Span, &'static str)>) -> Vec<Highlight> {
    tokens.retain(|(span, _)| span.start < span.end);
    tokens.sort_unstable();
    let mut styles: BTreeMap<&'static str, Vec<usize>> = BTreeMap::new();
    for (span, style) in tokens {
        styles
            .entry(style)
            .or_default()
            .extend([span.start, span.end]);
    }
    let one = |(style, spans)| Highlight { style, spans };
    styles.into_iter().map(one).collect()
}

/// A problem at `span` of `text`; an empty span takes a character beside it on its line, so
/// that there is something to mark.
pub fn diagnostic(
    text: &str,
    span: Span,
    severity: &'static str,
    key: &'static str,
    params: Vec<(&'static str, String)>,
) -> Diagnostic {
    let mut span = span;
    if span.start == span.end {
        let same_line = |c: &char| !matches!(c, '\n' | '\r');
        if let Some(c) = text[..span.start].chars().next_back().filter(same_line) {
            span.start -= c.len_utf8();
        } else if let Some(c) = text[span.end..].chars().next().filter(same_line) {
            span.end += c.len_utf8();
        }
    }
    let params = params.into_iter();
    Diagnostic {
        start: span.start,
        end: span.end,
        severity,
        key,
        params: params
            .map(|(name, value)| (name.to_string(), Json::String(value)))
            .collect(),
    }
}
