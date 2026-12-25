//! Completion, places and hover in a script.

use std::collections::{BTreeSet, HashSet};
use std::sync::OnceLock;

use serde_json::{Value, json};

use crate::scan::{Name, Script, Span, What, scan};
use crate::words::{BUILTINS, KEYWORDS, VARIABLES};

/// The most programs offered at once.
const MOST: usize = 200;

/// The programs on the search path whose names begin with `start`.
pub fn programs(start: &str) -> Vec<String> {
    static ALL: OnceLock<BTreeSet<String>> = OnceLock::new();
    let all = ALL.get_or_init(|| {
        let path = devforge_base::programs::search_path()
            .map(std::ffi::OsStr::to_os_string)
            .or_else(|| std::env::var_os("PATH"))
            .unwrap_or_default();
        std::env::split_paths(&path)
            .filter_map(|folder| std::fs::read_dir(folder).ok())
            .flatten()
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .map(|name| name.strip_suffix(".exe").unwrap_or(&name).to_string())
            .filter(|name| !name.starts_with('.') && !name.contains(char::is_whitespace))
            .collect()
    });
    all.range(start.to_string()..)
        .take_while(|name| name.starts_with(start))
        .take(MOST)
        .cloned()
        .collect()
}

fn is_declared(text: &str, script: &Script, name: &Name) -> bool {
    script
        .names
        .iter()
        .any(|n| n.declares && n.what == name.what && n.span.of(text) == name.span.of(text))
}

/// The name at `offset` the script declares somewhere.
fn named(text: &str, script: &Script, offset: usize) -> Option<Name> {
    let found = script.names.iter().find(|n| n.span.touches(offset))?;
    is_declared(text, script, found).then_some(*found)
}

/// Where the name at `offset` is declared: the last time before it, or else the first.
pub fn definition(text: &str, offset: usize) -> Option<Span> {
    let script = scan(text);
    let name = named(text, &script, offset)?;
    let all = || {
        script
            .names
            .iter()
            .filter(|n| n.declares && n.what == name.what)
            .filter(|n| n.span.of(text) == name.span.of(text))
            .map(|n| n.span)
    };
    let before = all().rfind(|span| span.end < name.span.start);
    if name.declares {
        // The first one, from any of them.
        return all().next();
    }
    before.or_else(|| all().next())
}

/// Every place that names what is at `offset`.
pub fn references(text: &str, offset: usize) -> Vec<Span> {
    let script = scan(text);
    let Some(name) = named(text, &script, offset) else {
        return Vec::new();
    };
    script
        .names
        .iter()
        .filter(|n| n.what == name.what && n.span.of(text) == name.span.of(text))
        .map(|n| n.span)
        .collect()
}

/// The line that declares the name at `offset`, with the comment above a function.
pub fn hover(text: &str, offset: usize) -> Option<(String, Span)> {
    let script = scan(text);
    let name = named(text, &script, offset)?;
    let declared = definition(text, offset)?;
    let start = text[..declared.start].rfind('\n').map_or(0, |p| p + 1);
    let line = text[start..].lines().next().unwrap_or_default().trim();
    let mut above: Vec<&str> = Vec::new();
    if name.what == What::Function {
        for line in text[..start].lines().rev() {
            let Some(comment) = line.trim().strip_prefix('#') else {
                break;
            };
            if !comment.starts_with('!') {
                above.push(comment.strip_prefix(' ').unwrap_or(comment));
            }
        }
        above.reverse();
    }
    let mut shown = format!("```shell\n{line}\n```");
    if !above.is_empty() {
        // As it is written: it is no Markdown.
        shown.push_str(&format!(
            "\n\n```text\n{}\n```",
            above.join("\n").replace("```", "'''")
        ));
    }
    Some((shown, name.span))
}

fn item(label: &str, kind: &str, insert: &str, span: Span) -> Value {
    json!({ "label": label, "kind": kind, "insert": insert, "start": span.start, "end": span.end })
}

/// What can be written at `offset`; `programs` answers those beginning with a text.
pub fn complete(text: &str, offset: usize, programs: &dyn Fn(&str) -> Vec<String>) -> Vec<Value> {
    if !text.is_char_boundary(offset) {
        return Vec::new();
    }
    let script = scan(text);
    if script
        .comments
        .iter()
        .any(|c| c.start < offset && offset <= c.end)
    {
        return Vec::new();
    }
    let start = text[..offset]
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map_or(0, |p| {
            p + text[p..].chars().next().map_or(1, char::len_utf8)
        });
    let span = Span::new(start, offset);
    let declared = |what: What| {
        let mut seen = HashSet::new();
        script
            .names
            .iter()
            .filter(|n| n.declares && n.what == what && !n.span.touches(offset))
            .map(|n| n.span.of(text))
            .filter(|name| seen.insert(*name))
            .collect::<Vec<_>>()
    };
    let before = &text[..start];
    let braced = before.ends_with("${");
    if braced || before.ends_with('$') && !before.ends_with("\\$") {
        let close = if braced && !text[offset..].starts_with('}') {
            "}"
        } else {
            ""
        };
        let own = declared(What::Variable);
        return own
            .iter()
            .copied()
            .chain(VARIABLES.into_iter().filter(|name| !own.contains(name)))
            .map(|name| item(name, "variable", &format!("{name}{close}"), span))
            .collect();
    }
    // The word being written, when it names a command.
    let command = script.names.iter().find(|n| {
        n.what == What::Function && !n.declares && n.span.start < offset && offset <= n.span.end
    });
    let Some(command) = command else {
        return Vec::new();
    };
    let span = Span::new(command.span.start, offset);
    let typed = span.of(text);
    if typed.contains(['/', '$', '"', '\'', '`']) {
        return Vec::new();
    }
    let functions = declared(What::Function);
    let mut seen: HashSet<String> = HashSet::new();
    let known = functions
        .iter()
        .map(|name| (*name, "function"))
        .chain(KEYWORDS.into_iter().map(|name| (name, "keyword")))
        .chain(BUILTINS.into_iter().map(|name| (name, "function")));
    let mut items: Vec<Value> = known
        .filter(|(name, _)| seen.insert((*name).to_string()))
        .map(|(name, kind)| item(name, kind, name, span))
        .collect();
    items.extend(
        programs(typed)
            .iter()
            .filter(|name| !seen.contains(*name))
            .map(|name| item(name, "text", name, span)),
    );
    items
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
