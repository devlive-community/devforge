//! Help in writing rules: the keys there are, their values, and what they mean.

use serde_json::{Value, json};

use crate::rules::{Line, read};

/// A key, its values and what it says.
struct Key(&'static str, &'static [&'static str], &'static str);

const BOOLEANS: &[&str] = &["true", "false", "unset"];

const KEYS: &[Key] = &[
    Key(
        "root",
        &["true"],
        "`true` ends the search for `.editorconfig` files in the folders above. It stands before the first section.",
    ),
    Key(
        "indent_style",
        &["space", "tab", "unset"],
        "Whether a level is indented with spaces or tabs.",
    ),
    Key(
        "indent_size",
        &["2", "4", "8", "tab", "unset"],
        "The columns of a level; `tab` takes them from `tab_width`.",
    ),
    Key(
        "tab_width",
        &["2", "4", "8", "unset"],
        "The columns of a tab; `indent_size` if it is not there.",
    ),
    Key(
        "end_of_line",
        &["lf", "crlf", "cr", "unset"],
        "How the lines of a file end once it is saved.",
    ),
    Key(
        "charset",
        &[
            "utf-8",
            "utf-8-bom",
            "utf-16be",
            "utf-16le",
            "latin1",
            "unset",
        ],
        "The encoding a file is saved in. A file in an encoding that is not Unicode keeps it.",
    ),
    Key(
        "trim_trailing_whitespace",
        BOOLEANS,
        "Whether spaces and tabs at the ends of lines are removed as a file is saved.",
    ),
    Key(
        "insert_final_newline",
        BOOLEANS,
        "Whether a file ends with a line end once it is saved.",
    ),
];

/// The line of `text` around `offset`: where it starts, and what it is.
fn line_at(text: &str, offset: usize) -> Option<(usize, &str)> {
    let start = text.get(..offset)?.rfind('\n').map_or(0, |at| at + 1);
    let end = text[start..].find('\n').map_or(text.len(), |at| start + at);
    Some((start, text[start..end].trim_end_matches('\r')))
}

/// Whether a section is above `start`, and the keys of the part of the file `start` is in.
fn around(text: &str, start: usize) -> (bool, Vec<String>) {
    let key = |line: &str| match read(line) {
        Line::Pair(key, _) => Some(key.to_lowercase()),
        _ => None,
    };
    let is_section = |line: &&str| matches!(read(line), Line::Section(_));
    let above: Vec<&str> = text[..start].lines().collect();
    let section = above.iter().rposition(is_section);
    let mut keys: Vec<String> = above[section.map_or(0, |at| at + 1)..]
        .iter()
        .filter_map(|line| key(line))
        .collect();
    let below = text[start..].lines().skip(1);
    keys.extend(below.take_while(|line| !is_section(line)).filter_map(key));
    (section.is_some(), keys)
}

pub fn complete(text: &str, offset: usize) -> Vec<Value> {
    let Some((start, _)) = line_at(text, offset) else {
        return Vec::new();
    };
    let before = &text[start..offset];
    let begun = before.trim_start();
    if begun.starts_with(['#', ';']) {
        return Vec::new();
    }
    let item = |label: &str, kind: &str, insert: String, from: usize, about: Option<&str>| {
        json!({
            "label": label, "kind": kind, "insert": insert, "documentation": about,
            "start": from, "end": offset,
        })
    };
    if begun.starts_with('[') {
        let from = offset - begun.len();
        // The bracket that closes it may be there already.
        let closed = text[offset..].starts_with(']');
        return ["[*]", "[*.md]", "[*.{js,ts}]", "[Makefile]"]
            .iter()
            .map(|section| {
                let insert = section.strip_suffix(']').filter(|_| closed);
                item(
                    section,
                    "value",
                    insert.unwrap_or(section).to_string(),
                    from,
                    None,
                )
            })
            .collect();
    }
    if let Some((key, value)) = before.split_once(['=', ':']) {
        let key = key.trim().to_lowercase();
        let value = value.trim_start();
        let from = offset - value.len();
        let known = KEYS.iter().find(|known| known.0 == key);
        return known
            .into_iter()
            .flat_map(|known| known.1)
            .map(|value| item(value, "value", value.to_string(), from, None))
            .collect();
    }
    let (in_section, there) = around(text, start);
    let from = offset - begun.len();
    KEYS.iter()
        .filter(|key| (key.0 == "root") != in_section && !there.iter().any(|k| k == key.0))
        .map(|key| {
            item(
                key.0,
                "property",
                format!("{} = ", key.0),
                from,
                Some(key.2),
            )
        })
        .collect()
}

/// What the key at `offset` says.
pub fn hover(text: &str, offset: usize) -> Option<Value> {
    let (start, line) = line_at(text, offset)?;
    let Line::Pair(key, _) = read(line) else {
        return None;
    };
    let from = start + line.find(key)?;
    let known = KEYS
        .iter()
        .find(|known| known.0.eq_ignore_ascii_case(key))?;
    let values: Vec<String> = known.1.iter().map(|value| format!("`{value}`")).collect();
    (from..=from + key.len()).contains(&offset).then(|| {
        json!({
            "markdown": format!("**{}**\n\n{}\n\n{}", known.0, known.2, values.join(", ")),
            "start": from, "end": from + key.len(),
        })
    })
}

#[cfg(test)]
#[path = "keys_test.rs"]
mod tests;
