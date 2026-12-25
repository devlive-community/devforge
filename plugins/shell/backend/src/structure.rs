//! What the editor shows of a script: colors, folds, the outline of functions, selection ranges
//! and what is not closed.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::scan::{Function, Span, scan};
use crate::words::BUILTINS;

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
    pub params: Map<String, Value>,
}

impl Diagnostic {
    pub fn new(span: Span, severity: &'static str, key: &'static str, name: &str) -> Self {
        let mut params = Map::new();
        params.insert("name".into(), json!(name));
        Self {
            start: span.start,
            end: span.end,
            severity,
            key,
            params,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Structure {
    pub folds: Vec<Span>,
    pub outline: Vec<OutlineNode>,
    pub ranges: Vec<Span>,
    pub diagnostics: Vec<Diagnostic>,
    pub highlights: Vec<Highlight>,
}

/// The spans of each style, as the editor takes them.
pub fn highlights(pieces: impl IntoIterator<Item = (&'static str, Span)>) -> Vec<Highlight> {
    let mut styles: BTreeMap<&'static str, Vec<Span>> = BTreeMap::new();
    for (style, span) in pieces {
        styles.entry(style).or_default().push(span);
    }
    styles
        .into_iter()
        .map(|(style, mut spans)| {
            spans.sort_unstable();
            let spans = spans.iter().flat_map(|s| [s.start, s.end]).collect();
            Highlight { style, spans }
        })
        .collect()
}

/// Comments on lines one after the other, as one; `text` between two holds the line break.
pub fn comment_blocks(text: &str, comments: &[Span]) -> Vec<Span> {
    let mut blocks: Vec<Span> = Vec::new();
    for &comment in comments {
        match blocks.last_mut() {
            Some(last)
                if text[last.end..comment.start].trim().is_empty()
                    && text[last.end..comment.start].matches('\n').count() == 1 =>
            {
                last.end = comment.end;
            }
            _ => blocks.push(comment),
        }
    }
    blocks.retain(|block| block.of(text).contains('\n'));
    blocks
}

/// The functions with those declared in their bodies inside them; `all` is in order.
fn outline(text: &str, all: &[Function]) -> Vec<OutlineNode> {
    let mut nodes = Vec::new();
    let mut rest = all;
    while let Some((function, others)) = rest.split_first() {
        let inside = others
            .iter()
            .take_while(|other| other.whole.start < function.whole.end)
            .count();
        nodes.push(OutlineNode {
            name: function.name.of(text).to_string(),
            detail: None,
            kind: "function",
            start: function.whole.start,
            end: function.whole.end,
            children: outline(text, &others[..inside]),
        });
        rest = &others[inside..];
    }
    nodes
}

/// The structure of `text`; zsh writes some things in ways that look wrong here, so its scripts
/// get no problems.
pub fn analyze(text: &str, zsh: bool) -> Structure {
    let script = scan(text);
    let mut folds = script.blocks.clone();
    folds.extend(script.functions.iter().map(|function| function.whole));
    folds.extend(comment_blocks(text, &script.comments));
    folds.retain(|span| span.of(text).contains('\n'));
    folds.sort_unstable();
    folds.dedup();
    let mut ranges = script.words.clone();
    ranges.extend(&script.blocks);
    ranges.extend(script.functions.iter().map(|function| function.whole));
    ranges.sort_unstable();
    ranges.dedup();
    let functions: Vec<&str> = script.functions.iter().map(|f| f.name.of(text)).collect();
    // Only what the shell knows itself and the script's functions stand out among commands.
    let pieces = script.pieces.iter().copied().filter(|(style, span)| {
        let word = span.of(text);
        *style != "function" || BUILTINS.contains(&word) || functions.contains(&word)
    });
    Structure {
        folds,
        outline: outline(text, &script.functions),
        ranges,
        highlights: highlights(pieces),
        diagnostics: script
            .problems
            .iter()
            .filter(|_| !zsh)
            .map(|p| Diagnostic::new(p.span, "error", p.key, &p.name))
            .collect(),
    }
}

#[cfg(test)]
#[path = "structure_test.rs"]
mod tests;
