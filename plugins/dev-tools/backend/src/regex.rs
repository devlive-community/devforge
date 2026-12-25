//! A regular expression tried on a text. The engine knows what Java's does in everyday use
//! (groups with names, looking ahead and behind, references back) and gives up on expressions
//! that would take forever.

use devforge_base::{Error, Result};
use fancy_regex::{Captures, Regex, RegexBuilder};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::convert::escaped;

/// The most matches told.
const MOST: usize = 1000;
/// How many steps back one match may take.
const STEPS: usize = 1_000_000;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Asked {
    pub pattern: String,
    pub text: String,
    /// What to put in place of the matches, as Java writes it (`$1`, `${name}`).
    pub replacement: Option<String>,
    #[serde(default)]
    pub ignore_case: bool,
    #[serde(default)]
    pub multi_line: bool,
    #[serde(default)]
    pub dot_all: bool,
}

fn expanded(replacement: &str, regex: &Regex, found: &Captures<'_, str>) -> Result<String> {
    let unknown = |group: &str| Error::new("tools.group-unknown").with("group", group);
    let mut out = String::new();
    let mut rest = replacement;
    while let Some(at) = rest.find(['$', '\\']) {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        if rest[at..].starts_with('\\') {
            let next = after.chars().next().ok_or_else(|| unknown("\\"))?;
            out.push(next);
            rest = &after[next.len_utf8()..];
        } else if let Some(named) = after.strip_prefix('{') {
            let end = named.find('}').ok_or_else(|| unknown(named))?;
            let name = &named[..end];
            if !regex.capture_names().flatten().any(|known| known == name) {
                return Err(unknown(name));
            }
            out.push_str(found.name(name).map_or("", |m| m.as_str()));
            rest = &named[end + 1..];
        } else {
            // As many digits as there is a group for.
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            let taken = (1..=digits)
                .take_while(|n| after[..*n].parse().is_ok_and(|g: usize| g < found.len()))
                .last()
                .ok_or_else(|| {
                    unknown(&after[..digits.max(after.chars().next().map_or(0, char::len_utf8))])
                })?;
            let group = after[..taken].parse().unwrap_or(0);
            out.push_str(found.get(group).map_or("", |m| m.as_str()));
            rest = &after[taken..];
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// The matches (with places in UTF-16 units), the text with them replaced, and the pattern as
/// a Java string.
pub fn tried(asked: &Asked) -> Result<Value> {
    let regex = RegexBuilder::new(&asked.pattern)
        .case_insensitive(asked.ignore_case)
        .multi_line(asked.multi_line)
        .dot_matches_new_line(asked.dot_all)
        .backtrack_limit(STEPS)
        .build()
        .map_err(|error| Error::new("tools.regex-invalid").with("reason", error.to_string()))?;
    let names: Vec<Option<&str>> = regex.capture_names().collect();
    let text = asked.text.as_str();
    let mut matches = Vec::new();
    let mut limited = false;
    let mut replaced = String::new();
    // Up to where the text was counted, in bytes and in UTF-16 units.
    let (mut at, mut units) = (0, 0);
    for found in regex.captures_iter(text) {
        let found = found.map_err(|_| Error::new("tools.regex-too-slow"))?;
        let Some(whole) = found.get(0) else { continue };
        if matches.len() == MOST {
            limited = true;
            break;
        }
        let between = &text[at..whole.start()];
        if let Some(replacement) = &asked.replacement {
            replaced.push_str(between);
            replaced.push_str(&expanded(replacement, &regex, &found)?);
        }
        let from = units + between.encode_utf16().count();
        units = from + whole.as_str().encode_utf16().count();
        at = whole.end();
        let groups: Vec<Value> = (1..found.len())
            .map(|group| {
                let name = names.get(group).copied().flatten();
                json!({ "name": name, "text": found.get(group).map(|m| m.as_str()) })
            })
            .collect();
        matches
            .push(json!({ "from": from, "to": units, "text": whole.as_str(), "groups": groups }));
    }
    replaced.push_str(&text[at..]);
    Ok(json!({
        "matches": matches,
        "limited": limited,
        "replaced": asked.replacement.as_ref().map(|_| replaced),
        "java": format!("\"{}\"", escaped(&asked.pattern)),
    }))
}

#[cfg(test)]
#[path = "regex_test.rs"]
mod tests;
