//! What `.editorconfig` files say about a file.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::glob;

/// The name of the files with the rules.
const NAME: &str = ".editorconfig";
/// Larger files hold no rules.
const MOST_BYTES: u64 = 1 << 20;

/// A line of a file with rules.
#[derive(Debug, PartialEq, Eq)]
pub enum Line<'a> {
    Section(&'a str),
    /// A key and its value, as they are written.
    Pair(&'a str, &'a str),
    /// A comment, nothing, or something that is no rule.
    Other,
}

pub fn read(line: &str) -> Line<'_> {
    let line = line.trim();
    if line.starts_with(['#', ';']) {
        return Line::Other;
    }
    if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
        return Line::Section(section);
    }
    match line.split_once(['=', ':']) {
        Some((key, value)) if !key.trim().is_empty() => {
            let value = value.trim();
            // A comment after the value, as older files have it.
            let end = [" #", " ;"]
                .iter()
                .filter_map(|sign| value.find(sign))
                .min();
            Line::Pair(key.trim(), value[..end.unwrap_or(value.len())].trim_end())
        }
        _ => Line::Other,
    }
}

/// What `text`, the rules in a folder, says about the file at `path` from that folder on, and
/// whether no folder above is to be looked at.
fn said(text: &str, path: &str) -> (Vec<(String, String)>, bool) {
    let (mut found, mut root, mut about) = (Vec::new(), false, None);
    for line in text.trim_start_matches('\u{feff}').lines() {
        match read(line) {
            Line::Section(pattern) => about = Some(glob::is_about(pattern, path)),
            Line::Pair(key, value) => {
                let key = key.to_lowercase();
                match about {
                    None => root = root || (key == "root" && value.eq_ignore_ascii_case("true")),
                    Some(true) => found.push((key, value.to_lowercase())),
                    Some(false) => {}
                }
            }
            Line::Other => {}
        }
    }
    (found, root)
}

/// The keys and values that hold for the file at `path`: the rules nearest to it go before
/// those of folders above, and later ones before earlier ones.
pub fn properties(path: &Path) -> BTreeMap<String, String> {
    let mut files = Vec::new();
    for folder in path.ancestors().skip(1) {
        let rules = folder.join(NAME);
        if !fs::metadata(&rules).is_ok_and(|m| m.is_file() && m.len() <= MOST_BYTES) {
            continue;
        }
        let (Ok(bytes), Ok(inner)) = (fs::read(&rules), path.strip_prefix(folder)) else {
            continue;
        };
        let parts: Vec<_> = inner.iter().map(|part| part.to_string_lossy()).collect();
        let (found, root) = said(&String::from_utf8_lossy(&bytes), &parts.join("/"));
        files.push(found);
        if root {
            break;
        }
    }
    let mut all: BTreeMap<String, String> = files.into_iter().rev().flatten().collect();
    all.retain(|_, value| value != "unset");
    all
}

/// The columns a value names.
fn columns(value: Option<&String>) -> Option<u8> {
    value?.parse().ok().filter(|n| (1..=32).contains(n))
}

/// `properties` as the IDE reads them.
pub fn style(properties: &BTreeMap<String, String>) -> Value {
    let of = |key: &str| properties.get(key);
    let word = |key: &str| of(key).map(String::as_str);
    let mut style = Map::new();
    let mut set = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            style.insert(key.to_string(), value);
        }
    };
    let by_tab = word("indent_size") == Some("tab");
    let tabs = match word("indent_style") {
        Some("tab") => Some(true),
        Some("space") => Some(false),
        _ => by_tab.then_some(true),
    };
    let width = columns(of("tab_width"));
    let size = if by_tab {
        width
    } else {
        columns(of("indent_size"))
    };
    set("tabs", tabs.map(Value::from));
    set(
        "size",
        size.or(width.filter(|_| tabs == Some(true)))
            .map(Value::from),
    );
    set("tabWidth", width.or(size).map(Value::from));
    let separator = match word("end_of_line") {
        Some("lf") => Some("lf"),
        Some("crlf") => Some("crLf"),
        Some("cr") => Some("cr"),
        _ => None,
    };
    set("lineSeparator", separator.map(Value::from));
    let encoding = match word("charset") {
        Some("utf-8") => Some(("UTF-8", false)),
        Some("utf-8-bom") => Some(("UTF-8", true)),
        Some("utf-16be") => Some(("UTF-16BE", true)),
        Some("utf-16le") => Some(("UTF-16LE", true)),
        Some("latin1") => Some(("windows-1252", false)),
        _ => None,
    };
    set("encoding", encoding.map(|(name, _)| json!(name)));
    set("bom", encoding.map(|(_, bom)| json!(bom)));
    let yes = |key: &str| word(key)?.parse::<bool>().ok().map(Value::from);
    set("trimTrailingWhitespace", yes("trim_trailing_whitespace"));
    set("finalNewline", yes("insert_final_newline"));
    Value::Object(style)
}

#[cfg(test)]
#[path = "rules_test.rs"]
mod tests;
