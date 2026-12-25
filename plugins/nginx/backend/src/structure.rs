//! What the editor shows of a configuration: colors, folds, the outline of blocks, selection
//! ranges and problems.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::names;
use crate::parse::{Config, Span, parse};
use crate::words::{TABLES, directive, meant};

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

fn highlights(text: &str, config: &Config) -> Vec<Highlight> {
    let mut styles: BTreeMap<&'static str, Vec<Span>> = BTreeMap::new();
    let mut add = |style, start: usize, end: usize| {
        if start < end {
            styles.entry(style).or_default().push(Span::new(start, end));
        }
    };
    for comment in &config.comments {
        add("comment", comment.start, comment.end);
    }
    for (index, directive) in config.directives.iter().enumerate() {
        let in_table = config
            .around(text, index)
            .next()
            .is_some_and(|name| TABLES.contains(&name));
        let mut words = directive.args.clone();
        if in_table {
            words.insert(0, directive.name);
        } else {
            add("keyword", directive.name.start, directive.name.end);
        }
        for word in words {
            let written = word.of(text);
            let quoted = written.starts_with(['"', '\'']);
            let number = written.starts_with(|c: char| c.is_ascii_digit())
                && written
                    .trim_end_matches(char::is_alphabetic)
                    .bytes()
                    .all(|b| b.is_ascii_digit());
            let mut start = word.start;
            for variable in names::variables(text, word) {
                let braced = text[..variable.start].ends_with('{');
                let from = variable.start - if braced { 2 } else { 1 };
                let to =
                    variable.end + usize::from(braced && text[variable.end..].starts_with('}'));
                if quoted {
                    add("string", start, from);
                }
                add("constant", from, to);
                start = to;
            }
            if quoted {
                add("string", start, word.end);
            } else if number {
                add("number", word.start, word.end);
            } else if matches!(written, "on" | "off") {
                add("keyword", word.start, word.end);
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

/// The letter the block called `name` has in [`crate::words::Directive`].
pub fn context(name: &str) -> Option<char> {
    Some(match name {
        "events" => 'e',
        "http" => 'h',
        "server" => 's',
        "location" | "limit_except" => 'l',
        "if" => 'i',
        "upstream" => 'u',
        "stream" => 't',
        _ => return None,
    })
}

/// Where the directive at `index` is, when the file says: of one that is included into another
/// file, what is outside all blocks may be anywhere.
fn place(text: &str, config: &Config, index: usize) -> Option<char> {
    let inside = config.around(text, index).next()?;
    // The servers of `stream` and `mail` take other directives.
    let http = !config
        .around(text, index)
        .any(|name| matches!(name, "stream" | "mail"));
    context(inside).filter(|_| http)
}

fn problems(text: &str, config: &Config) -> Vec<Diagnostic> {
    let mut found = Vec::new();
    let mut add = |span: Span, severity, key, params: Value| {
        let Value::Object(params) = params else {
            return;
        };
        found.push(Diagnostic {
            start: span.start,
            end: span.end,
            severity,
            key,
            params,
        });
    };
    for problem in &config.problems {
        add(
            problem.span,
            "error",
            problem.key,
            json!({ "name": problem.name }),
        );
    }
    for (index, written) in config.directives.iter().enumerate() {
        let name = written.name.of(text);
        let Some(inside) = config.around(text, index).next() else {
            if directive(name).is_none()
                && let Some(meant) = meant(name)
            {
                add(
                    written.name,
                    "warning",
                    "nginx.meant",
                    json!({ "name": name, "meant": meant }),
                );
            }
            continue;
        };
        if TABLES.contains(&inside) {
            continue;
        }
        match directive(name) {
            Some((_, places)) => {
                if place(text, config, index).is_some_and(|at| !places.contains(at)) {
                    let params = json!({ "name": name, "block": inside });
                    add(written.name, "error", "nginx.wrong-place", params);
                }
            }
            None => {
                if let Some(meant) = meant(name) {
                    let params = json!({ "name": name, "meant": meant });
                    add(written.name, "warning", "nginx.meant", params);
                }
            }
        }
    }
    found.sort_by_key(|d| (d.start, d.end));
    found
}

/// The blocks inside the one at `parent`.
fn outline(text: &str, config: &Config, parent: Option<usize>) -> Vec<OutlineNode> {
    let blocks = config.directives.iter().enumerate();
    blocks
        .filter(|(_, d)| d.parent == parent && d.block.is_some())
        .map(|(index, d)| {
            let inner = |name: &str| {
                config
                    .directives
                    .iter()
                    .find(|d| d.parent == Some(index) && d.name.of(text) == name)
                    .map(|d| written(text, &d.args))
            };
            let args = written(text, &d.args);
            // A server is known by its names.
            let detail = if d.name.of(text) == "server" {
                inner("server_name")
                    .or_else(|| inner("listen"))
                    .unwrap_or_default()
            } else {
                args
            };
            OutlineNode {
                name: d.name.of(text).to_string(),
                detail: (!detail.is_empty()).then_some(detail),
                kind: "module",
                start: d.whole.start,
                end: d.whole.end,
                children: outline(text, config, Some(index)),
            }
        })
        .collect()
}

fn written(text: &str, args: &[Span]) -> String {
    let words: Vec<&str> = args.iter().map(|arg| arg.of(text)).collect();
    words.join(" ")
}

pub fn analyze(text: &str) -> Structure {
    let config = parse(text);
    let mut folds: Vec<Span> = config
        .directives
        .iter()
        .map(|d| d.whole)
        .chain(
            config
                .comments
                .iter()
                .fold(Vec::new(), |mut blocks: Vec<Span>, &comment| {
                    match blocks.last_mut() {
                        Some(last)
                            if text[last.end..comment.start].trim().is_empty()
                                && text[last.end..comment.start].matches('\n').count() == 1 =>
                        {
                            last.end = comment.end;
                        }
                        _ => blocks.push(comment),
                    }
                    blocks
                }),
        )
        .filter(|span| span.of(text).contains('\n'))
        .collect();
    folds.sort_unstable();
    let mut ranges: Vec<Span> = config
        .directives
        .iter()
        .flat_map(|d| {
            [d.name, d.whole]
                .into_iter()
                .chain(d.args.iter().copied())
                .chain(d.block)
        })
        .collect();
    ranges.sort_unstable();
    ranges.dedup();
    Structure {
        folds,
        outline: outline(text, &config, None),
        ranges,
        diagnostics: problems(text, &config),
        highlights: highlights(text, &config),
    }
}

#[cfg(test)]
#[path = "structure_test.rs"]
mod tests;
