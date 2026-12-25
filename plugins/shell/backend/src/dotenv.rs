//! `.env` files: a `NAME=value` a line, `#` comments, `export` in front, and `$NAME` or
//! `${NAME}` in values that are not in single quotes.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::scan::{Span, is_identifier};
use crate::structure::{Diagnostic, OutlineNode, Structure, comment_blocks, highlights};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: Span,
    /// With its quotes; it may go over several lines.
    value: Span,
    /// The names in it that stand for others, without `$` and braces.
    uses: Vec<Span>,
}

#[derive(Debug, Default)]
struct Env {
    entries: Vec<Entry>,
    comments: Vec<Span>,
    exports: Vec<Span>,
    /// Lines that are none of these, and quotes nothing closes.
    wrong: Vec<Span>,
    open: Vec<Span>,
}

/// The names `$NAME` and `${NAME…}` in `value` stand for.
fn uses(text: &str, value: Span) -> Vec<Span> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = value.start;
    while at < value.end {
        match bytes[at] {
            b'\\' => at += 2,
            b'$' => {
                let start = at + 1 + usize::from(bytes.get(at + 1) == Some(&b'{'));
                let end = start.min(value.end)
                    + text[start.min(value.end)..value.end]
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .unwrap_or(value.end - start.min(value.end));
                if start < end && is_identifier(&text[start..end]) {
                    found.push(Span::new(start, end));
                }
                at = end.max(at + 1);
            }
            _ => at += 1,
        }
    }
    found
}

fn read(text: &str) -> Env {
    let mut env = Env::default();
    let mut at = 0;
    while at < text.len() {
        let line_end = text[at..].find('\n').map_or(text.len(), |p| at + p);
        let start = at + text[at..line_end].len() - text[at..line_end].trim_start().len();
        let end = at + text[at..line_end].trim_end().len();
        at = line_end + 1;
        if start >= end {
            continue;
        }
        if text[start..].starts_with('#') {
            env.comments.push(Span::new(start, end));
            continue;
        }
        let mut name_start = start;
        if let Some(rest) = text[start..end].strip_prefix("export")
            && rest.starts_with([' ', '\t'])
        {
            env.exports.push(Span::new(start, start + 6));
            name_start = end - rest.trim_start().len();
        }
        let Some(equals) = text[name_start..end].find('=').map(|p| name_start + p) else {
            env.wrong.push(Span::new(start, end));
            continue;
        };
        let name = Span::new(
            name_start,
            name_start + text[name_start..equals].trim_end().len(),
        );
        let correct = !name.of(text).is_empty()
            && name
                .of(text)
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'));
        if !correct {
            env.wrong.push(Span::new(start, end));
            continue;
        }
        let from =
            equals + 1 + text[equals + 1..end].len() - text[equals + 1..end].trim_start().len();
        let quote = text[from..end]
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\'' | '`'));
        let value = if let Some(quote) = quote {
            let mut close = None;
            let mut escaped = false;
            for (p, c) in text[from + 1..].char_indices() {
                if escaped {
                    escaped = false;
                } else if c == '\\' && quote == '"' {
                    escaped = true;
                } else if c == quote {
                    close = Some(from + 1 + p + 1);
                    break;
                }
            }
            if let Some(close) = close {
                let line_end = text[close..].find('\n').map_or(text.len(), |p| close + p);
                if let Some(comment) = text[close..line_end].find('#') {
                    let end = close + text[close..line_end].trim_end().len();
                    env.comments.push(Span::new(close + comment, end));
                }
                at = line_end + 1;
                Span::new(from, close)
            } else {
                env.open.push(Span::new(from, from + 1));
                Span::new(from, end)
            }
        } else {
            let comment = text[from..end]
                .match_indices('#')
                .map(|(p, _)| from + p)
                .find(|p| text[..*p].ends_with([' ', '\t']));
            if let Some(comment) = comment {
                env.comments.push(Span::new(comment, end));
            }
            let stop = comment.unwrap_or(end);
            Span::new(from, from + text[from..stop].trim_end().len())
        };
        let uses = if quote == Some('\'') {
            Vec::new()
        } else {
            uses(text, value)
        };
        env.entries.push(Entry { name, value, uses });
    }
    env
}

/// The structure of `text`. The outline leaves the values out: they may be secrets.
pub fn analyze(text: &str) -> Structure {
    let env = read(text);
    let mut pieces: Vec<(&'static str, Span)> = Vec::new();
    pieces.extend(env.comments.iter().map(|span| ("comment", *span)));
    pieces.extend(env.exports.iter().map(|span| ("keyword", *span)));
    let mut diagnostics = Vec::new();
    let mut seen: HashMap<&str, Span> = HashMap::new();
    for entry in &env.entries {
        pieces.push(("property", entry.name));
        let mut start = entry.value.start;
        for name in &entry.uses {
            let open = name.start
                - if text[..name.start].ends_with('{') {
                    2
                } else {
                    1
                };
            pieces.push(("string", Span::new(start, open)));
            pieces.push(("constant", Span::new(open, name.end)));
            start = name.end;
        }
        pieces.push(("string", Span::new(start, entry.value.end)));
        let name = entry.name.of(text);
        if seen.insert(name, entry.name).is_some() {
            diagnostics.push(Diagnostic::new(
                entry.name,
                "warning",
                "dotenv.duplicate",
                name,
            ));
        }
    }
    pieces.retain(|(_, span)| span.start < span.end);
    diagnostics.extend(
        env.wrong
            .iter()
            .map(|span| Diagnostic::new(*span, "error", "dotenv.no-value", span.of(text))),
    );
    diagnostics.extend(
        env.open
            .iter()
            .map(|span| Diagnostic::new(*span, "error", "shell.open-quote", span.of(text))),
    );
    diagnostics.sort_by_key(|d| d.start);
    let whole = |entry: &Entry| Span::new(entry.name.start, entry.value.end.max(entry.name.end));
    let mut folds = comment_blocks(text, &env.comments);
    folds.extend(
        env.entries
            .iter()
            .map(whole)
            .filter(|s| s.of(text).contains('\n')),
    );
    folds.sort_unstable();
    let mut ranges: Vec<Span> = env
        .entries
        .iter()
        .flat_map(|entry| [entry.name, entry.value, whole(entry)])
        .filter(|span| span.start < span.end)
        .collect();
    ranges.sort_unstable();
    ranges.dedup();
    let outline = env
        .entries
        .iter()
        .map(|entry| OutlineNode {
            name: entry.name.of(text).to_string(),
            detail: None,
            kind: "property",
            start: whole(entry).start,
            end: whole(entry).end,
            children: Vec::new(),
        })
        .collect();
    Structure {
        folds,
        outline,
        ranges,
        diagnostics,
        highlights: highlights(pieces),
    }
}

/// The name at `offset`, and everywhere it is, where it is given a value first.
fn places(text: &str, offset: usize) -> (Vec<Span>, Vec<Span>) {
    let env = read(text);
    let all = || {
        env.entries
            .iter()
            .flat_map(|e| std::iter::once(&e.name).chain(&e.uses))
    };
    let Some(name) = all().find(|span| span.touches(offset)).map(|s| s.of(text)) else {
        return (Vec::new(), Vec::new());
    };
    let same = |span: &&Span| span.of(text) == name;
    let given = env.entries.iter().map(|e| &e.name).filter(same).copied();
    let used = env
        .entries
        .iter()
        .flat_map(|e| &e.uses)
        .filter(same)
        .copied();
    (given.collect(), used.collect())
}

pub fn definition(text: &str, offset: usize) -> Option<Span> {
    places(text, offset).0.first().copied()
}

pub fn references(text: &str, offset: usize) -> Vec<Span> {
    let (mut given, used) = places(text, offset);
    if !given.is_empty() {
        given.extend(used);
    }
    given.sort_unstable();
    given
}

/// The names of the file after a `$`.
pub fn complete(text: &str, offset: usize) -> Vec<Value> {
    if !text.is_char_boundary(offset) {
        return Vec::new();
    }
    let start = text[..offset]
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map_or(0, |p| {
            p + text[p..].chars().next().map_or(1, char::len_utf8)
        });
    let braced = text[..start].ends_with("${");
    if !braced && !text[..start].ends_with('$') {
        return Vec::new();
    }
    let close = if braced && !text[offset..].starts_with('}') {
        "}"
    } else {
        ""
    };
    let mut seen = HashSet::new();
    read(text)
        .entries
        .iter()
        .map(|entry| entry.name.of(text))
        .filter(|name| seen.insert(*name))
        .map(|name| {
            json!({ "label": name, "kind": "variable", "insert": format!("{name}{close}"),
                "start": start, "end": offset })
        })
        .collect()
}

#[cfg(test)]
#[path = "dotenv_test.rs"]
mod tests;
