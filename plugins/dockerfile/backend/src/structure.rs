//! What the editor shows of a Dockerfile: colors, folds, the outline of stages and
//! instructions, selection ranges and problems.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::names::{self, uses};
use crate::parse::{Dockerfile, Instruction, Span, parse};
use crate::words::INSTRUCTIONS;

/// The longest text shown next to an instruction in the outline.
const DETAIL_MAX: usize = 80;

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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Structure {
    pub folds: Vec<Span>,
    pub outline: Vec<OutlineNode>,
    pub ranges: Vec<Span>,
    pub diagnostics: Vec<Diagnostic>,
    pub highlights: Vec<Highlight>,
}

/// The quoted pieces of `word`.
fn quoted(text: &str, word: Span) -> Vec<Span> {
    let mut found = Vec::new();
    let mut open: Option<(char, usize)> = None;
    let mut escaped = false;
    for (at, c) in word.of(text).char_indices() {
        let at = word.start + at;
        match open {
            _ if escaped => escaped = false,
            Some((quote, start)) if c == quote => {
                found.push(Span { start, end: at + 1 });
                open = None;
            }
            Some(('\'', _)) => {}
            _ if c == '\\' => escaped = true,
            None if matches!(c, '"' | '\'') => open = Some((c, at)),
            _ => {}
        }
    }
    if let Some((_, start)) = open {
        found.push(Span {
            start,
            end: word.end,
        });
    }
    found
}

/// `spans` without the parts `holes`, which are in order, cover.
fn without(spans: Vec<Span>, holes: &[Span]) -> Vec<Span> {
    let mut left = Vec::new();
    for mut span in spans {
        for hole in holes {
            if hole.end <= span.start || hole.start >= span.end {
                continue;
            }
            if hole.start > span.start {
                left.push(Span {
                    start: span.start,
                    end: hole.start,
                });
            }
            span.start = hole.end.min(span.end);
        }
        if span.start < span.end {
            left.push(span);
        }
    }
    left
}

fn highlights(text: &str, file: &Dockerfile) -> Vec<Highlight> {
    let mut styles: BTreeMap<&'static str, Vec<Span>> = BTreeMap::new();
    let mut add = |style, span| styles.entry(style).or_default().push(span);
    for &comment in &file.comments {
        add("comment", comment);
    }
    for instruction in &file.instructions {
        let (name, keyword, words) = instruction.work(text);
        add("keyword", instruction.keyword);
        if keyword != instruction.keyword {
            add("keyword", keyword);
        }
        let mut options = true;
        for (at, &word) in words.iter().enumerate() {
            options &= word.of(text).starts_with("--");
            let variables = uses(text, word);
            for &variable in &variables {
                add("constant", variable);
            }
            let is_as = name == "FROM" && at > 0 && word.of(text).eq_ignore_ascii_case("as");
            let is_command =
                name == "HEALTHCHECK" && !options && matches!(word.of(text), "CMD" | "NONE");
            if is_as || is_command {
                add("keyword", word);
            } else if options {
                let len = word.of(text).find('=').unwrap_or(word.end - word.start);
                let end = word.start + len;
                add("property", Span { end, ..word });
            } else {
                for piece in without(quoted(text, word), &variables) {
                    add("string", piece);
                }
            }
        }
        for heredoc in &instruction.heredocs {
            if heredoc.body.start < heredoc.body.end {
                add("string", heredoc.body);
            }
        }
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

fn problem(span: Span, severity: &'static str, key: &'static str, name: &str) -> Diagnostic {
    let mut params = Map::new();
    params.insert("name".into(), json!(name));
    Diagnostic {
        start: span.start,
        end: span.end,
        severity,
        key,
        params,
    }
}

fn problems(text: &str, file: &Dockerfile) -> Vec<Diagnostic> {
    let mut found = Vec::new();
    for instruction in &file.instructions {
        let (name, keyword, words) = instruction.work(text);
        if !INSTRUCTIONS.iter().any(|known| known.name == name) {
            let key = "dockerfile.unknown-instruction";
            found.push(problem(keyword, "error", key, keyword.of(text)));
            continue;
        }
        if words.is_empty() {
            found.push(problem(keyword, "error", "dockerfile.no-arguments", &name));
        }
        if instruction.stage.is_none() && name != "ARG" {
            found.push(problem(keyword, "error", "dockerfile.before-stage", &name));
        }
        for heredoc in instruction.heredocs.iter().filter(|h| !h.closed) {
            let key = "dockerfile.open-heredoc";
            found.push(problem(heredoc.opening, "error", key, &heredoc.name));
        }
    }
    for (at, stage) in file.stages.iter().enumerate() {
        let Some(name) = stage.name else { continue };
        let same = |other: &Span| other.of(text).eq_ignore_ascii_case(name.of(text));
        if file.stages[..at]
            .iter()
            .filter_map(|s| s.name.as_ref())
            .any(same)
        {
            let key = "dockerfile.duplicate-stage";
            found.push(problem(name, "warning", key, name.of(text)));
        }
    }
    found.sort_by_key(|d| (d.start, d.end));
    found
}

fn shown(text: &str, words: &[Span]) -> Option<String> {
    let line = words
        .iter()
        .map(|w| w.of(text))
        .collect::<Vec<_>>()
        .join(" ");
    let mut short: String = line.chars().take(DETAIL_MAX).collect();
    if short.len() < line.len() {
        short.push('…');
    }
    (!short.is_empty()).then_some(short)
}

fn outline(text: &str, file: &Dockerfile) -> Vec<OutlineNode> {
    let node = |instruction: &Instruction| OutlineNode {
        name: instruction.name.clone(),
        detail: shown(text, &instruction.words),
        kind: "property",
        start: instruction.span.start,
        end: instruction.span.end,
        children: Vec::new(),
    };
    let of = |stage| {
        let instructions = file.instructions.iter();
        instructions.filter(move |i| i.stage == stage).map(node)
    };
    let mut nodes: Vec<_> = of(None).collect();
    for (number, stage) in file.stages.iter().enumerate() {
        let from = &file.instructions[stage.from];
        let image = names::sources(text, from);
        let image = image.first().map_or("FROM", |span| span.of(text));
        nodes.push(OutlineNode {
            name: stage.name.map_or(image, |name| name.of(text)).to_string(),
            detail: stage.name.map(|_| image.to_string()),
            kind: "module",
            start: stage.span.start,
            end: stage.span.end,
            children: of(Some(number)).skip(1).collect(),
        });
    }
    nodes
}

/// The structure of `text`.
pub fn analyze(text: &str) -> Structure {
    let file = parse(text);
    let mut folds = Vec::new();
    let mut ranges = Vec::new();
    let lines = |span: Span| span.of(text).contains('\n');
    for instruction in &file.instructions {
        ranges.push(instruction.span);
        ranges.extend(&instruction.words);
        folds.extend(Some(instruction.span).filter(|s| lines(*s)));
    }
    for stage in &file.stages {
        ranges.push(stage.span);
        // One with only its FROM folds as that instruction, if at all.
        let whole = file.instructions[stage.from].span != stage.span;
        folds.extend(Some(stage.span).filter(|s| whole && lines(*s)));
    }
    // Comments on lines one after the other fold together.
    let mut block: Option<Span> = None;
    for &comment in &file.comments {
        let next = block.filter(|b| {
            let between = &text[b.end..comment.start];
            between.trim().is_empty() && between.matches('\n').count() == 1
        });
        if next.is_none() {
            folds.extend(block.filter(|b| lines(*b)));
        }
        block = Some(Span {
            start: next.map_or(comment.start, |b| b.start),
            end: comment.end,
        });
    }
    folds.extend(block.filter(|b| lines(*b)));
    folds.sort_unstable();
    ranges.sort_unstable();
    ranges.dedup();
    Structure {
        folds,
        outline: outline(text, &file),
        ranges,
        diagnostics: problems(text, &file),
        highlights: highlights(text, &file),
    }
}

#[cfg(test)]
#[path = "structure_test.rs"]
mod tests;
