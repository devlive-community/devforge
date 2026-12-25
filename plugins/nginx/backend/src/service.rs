//! Completion, places and hover in a configuration.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::names::{Name, What, all};
use crate::parse::{Config, Span, parse};
use crate::structure::context;
use crate::words::{BLOCKS, DIRECTIVES, SWITCHES, TABLES, VALUES, VARIABLES};

/// The name at `offset` the file declares, and all names of the file.
fn named(text: &str, config: &Config, offset: usize) -> Option<(Name, Vec<Name>)> {
    let names = all(text, config);
    let found = *names.iter().find(|n| n.span.touches(offset))?;
    let same: Vec<Name> = names
        .into_iter()
        .filter(|n| n.what == found.what && n.span.of(text) == found.span.of(text))
        .collect();
    same.iter().any(|n| n.declares).then_some((found, same))
}

/// Where the name at `offset` is declared.
pub fn definition(text: &str, offset: usize) -> Option<Span> {
    let config = parse(text);
    let (_, same) = named(text, &config, offset)?;
    same.iter().find(|n| n.declares).map(|n| n.span)
}

/// Every place that names what is at `offset`.
pub fn references(text: &str, offset: usize) -> Vec<Span> {
    let config = parse(text);
    named(text, &config, offset)
        .map(|(_, same)| same.iter().map(|n| n.span).collect())
        .unwrap_or_default()
}

/// The file the `include` at `offset` in the file at `path` names.
pub fn included(path: &Path, text: &str, offset: usize) -> Option<PathBuf> {
    let config = parse(text);
    let directive = config
        .directives
        .iter()
        .find(|d| d.name.of(text) == "include" && d.args.iter().any(|a| a.touches(offset)))?;
    let named = directive.args[0].of(text).trim_matches(['"', '\'']);
    // Names are from the folder of the main file, which is this one's or one above it.
    path.ancestors()
        .skip(1)
        .take(3)
        .map(|folder| folder.join(named))
        .find(|file| file.is_file())
}

/// The directive that declares the name at `offset`.
pub fn hover(text: &str, offset: usize) -> Option<(String, Span)> {
    let config = parse(text);
    let (found, same) = named(text, &config, offset)?;
    let declared = same.iter().find(|n| n.declares)?;
    let whole = config.directives[declared.at].whole.of(text);
    Some((format!("```nginx\n{whole}\n```"), found.span))
}

fn item(label: &str, kind: &str, insert: &str, span: Span) -> Value {
    json!({ "label": label, "kind": kind, "insert": insert, "start": span.start, "end": span.end })
}

/// What can be written at `offset`.
pub fn complete(text: &str, offset: usize) -> Vec<Value> {
    if !text.is_char_boundary(offset) {
        return Vec::new();
    }
    let config = parse(text);
    let inside = |span: &Span| span.start < offset && offset <= span.end;
    if config.comments.iter().any(inside) || config.code.iter().any(inside) {
        return Vec::new();
    }
    let start = text[..offset]
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map_or(0, |p| {
            p + text[p..].chars().next().map_or(1, char::len_utf8)
        });
    let span = Span::new(start, offset);
    let before = &text[..start];
    let names = all(text, &config);
    let declared = |what: What| {
        let mut seen = HashSet::new();
        names
            .iter()
            .filter(|n| n.declares && n.what == what && !n.span.touches(offset))
            .map(|n| n.span.of(text))
            .filter(|name| seen.insert(*name))
            .collect::<Vec<_>>()
    };
    let braced = before.ends_with("${");
    if braced || before.ends_with('$') {
        let close = if braced && !text[offset..].starts_with('}') {
            "}"
        } else {
            ""
        };
        let own = declared(What::Variable);
        return own
            .iter()
            .chain(VARIABLES.iter().filter(|name| !own.contains(name)))
            .map(|name| item(name, "variable", &format!("{name}{close}"), span))
            .collect();
    }
    // The words of the statement before the one being written.
    let words: Vec<&str> = {
        let from = config
            .comments
            .iter()
            .map(|c| c.end)
            .filter(|end| *end <= start)
            .chain(before.rfind([';', '{', '}']).map(|p| p + 1))
            .max()
            .unwrap_or(0);
        before[from..].split_whitespace().collect()
    };
    let holder = config.holder(offset);
    let block = holder.map(|at| config.directives[at].name.of(text));
    if block.is_some_and(|name| TABLES.contains(&name)) {
        return Vec::new();
    }
    let on_new_line = before.trim_end_matches([' ', '\t']).ends_with('\n');
    if words.is_empty()
        || on_new_line && !words.is_empty() && VALUES.iter().all(|v| v.0 != words[0])
    {
        if !before.is_empty()
            && !before.ends_with(|c: char| c.is_whitespace() || matches!(c, ';' | '{' | '}'))
        {
            return Vec::new();
        }
        // Outside all blocks may be anywhere: the file may be included into another.
        let place = block.and_then(context);
        return DIRECTIVES
            .iter()
            .filter(|(_, places)| place.is_none_or(|place| places.contains(place)))
            .map(|(name, _)| {
                let kind = if BLOCKS.contains(name) {
                    "module"
                } else {
                    "property"
                };
                item(name, kind, &format!("{name} "), span)
            })
            .collect();
    }
    let name = words[0];
    if matches!(
        name,
        "proxy_pass" | "grpc_pass" | "fastcgi_pass" | "uwsgi_pass"
    ) && (words.len() == 1 || before.ends_with("://"))
    {
        return declared(What::Upstream)
            .iter()
            .map(|name| item(name, "module", name, span))
            .collect();
    }
    if before.ends_with('@') {
        return declared(What::Location)
            .iter()
            .map(|name| item(name, "module", name.trim_start_matches('@'), span))
            .collect();
    }
    if !before.ends_with(char::is_whitespace) {
        return Vec::new();
    }
    if name == "access_log" && words.len() == 2 {
        return declared(What::Format)
            .iter()
            .map(|name| item(name, "constant", name, span))
            .collect();
    }
    let values = VALUES.iter().find(|v| v.0 == name).map(|v| v.1);
    let switch: &[&str] = if SWITCHES.contains(&name) && words.len() == 1 {
        &["on", "off"]
    } else {
        &[]
    };
    values
        .unwrap_or(switch)
        .iter()
        .map(|value| item(value, "keyword", value, span))
        .collect()
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
