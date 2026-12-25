//! The translations of a project: `.properties` files that differ only in the language at the
//! end of their name, `messages.properties` and `messages_zh_CN.properties`, are one
//! [`Bundle`]. What the Translations window shows and changes, and what code that names a key
//! completes, leads to and shows about it (the language service `translations`).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_properties_ide::{Entry, entries, escape_key, escape_value};
use serde::Deserialize;
use serde_json::{Value, json};

/// Folders with nothing written by hand.
const PASSED_OVER: [&str; 7] = [
    "node_modules",
    "target",
    "build",
    "out",
    "dist",
    "bin",
    "venv",
];
/// The most folders looked into.
const MOST_FOLDERS: usize = 20_000;
/// Names that are translations even with a single language.
const KNOWN: [&str; 2] = ["messages", "ValidationMessages"];

/// Reads the text of a file, as the editor holds it when it is open there.
pub trait Files {
    fn text(&self, path: &Path) -> Option<String>;
}

/// The file of one language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Translation {
    pub path: PathBuf,
    /// Such as `zh_CN`; empty for the file used when a language has no text.
    pub language: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub folder: PathBuf,
    pub name: String,
    /// The one without a language first.
    pub files: Vec<Translation>,
}

/// `messages_zh_CN` as `messages` and `zh_CN`.
fn split(stem: &str) -> (&str, &str) {
    let mut at = stem.len();
    let mut found = (stem, "");
    // From the shortest ending to the longest that is a language.
    while let Some(p) = stem[..at].rfind('_') {
        if p > 0 && is_language(&stem[p + 1..]) {
            found = (&stem[..p], &stem[p + 1..]);
        }
        at = p;
    }
    found
}

/// Whether `text` is a language with what may follow: `de`, `zh_CN`, `sr_Latn_RS`, `es_419`.
pub fn is_language(text: &str) -> bool {
    let mut parts = text.split('_').peekable();
    let all = |part: &str, test: fn(&u8) -> bool| part.as_bytes().iter().all(test);
    let language = parts
        .next()
        .is_some_and(|p| (2..=3).contains(&p.len()) && all(p, u8::is_ascii_lowercase));
    if !language {
        return false;
    }
    parts.next_if(|p| {
        p.len() == 4 && p.as_bytes()[0].is_ascii_uppercase() && all(&p[1..], u8::is_ascii_lowercase)
    });
    parts.next_if(|p| {
        (p.len() == 2 && all(p, u8::is_ascii_uppercase))
            || (p.len() == 3 && all(p, u8::is_ascii_digit))
    });
    parts.next().is_none()
}

/// The bundles under `project`, in the order of their paths.
pub fn find(project: &Path) -> Vec<Bundle> {
    let mut groups: BTreeMap<(PathBuf, String), Vec<Translation>> = BTreeMap::new();
    let mut left = vec![project.to_path_buf()];
    let mut seen = 0;
    while let Some(folder) = left.pop() {
        seen += 1;
        if seen > MOST_FOLDERS {
            break;
        }
        for entry in std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok())
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if !name.starts_with('.') && !PASSED_OVER.contains(&name.as_str()) {
                    left.push(entry.path());
                }
            } else if let Some(stem) = name.strip_suffix(".properties") {
                let (base, language) = split(stem);
                groups
                    .entry((folder.clone(), base.to_string()))
                    .or_default()
                    .push(Translation {
                        path: entry.path(),
                        language: language.to_string(),
                    });
            }
        }
    }
    groups
        .into_iter()
        .filter(|((_, name), files)| files.len() > 1 || KNOWN.contains(&name.as_str()))
        .map(|((folder, name), mut files)| {
            files.sort_by(|a, b| a.language.cmp(&b.language));
            Bundle {
                folder,
                name,
                files,
            }
        })
        .collect()
}

/// Zero-based line and UTF-16 columns of bytes `range` of `text`.
fn place(text: &str, range: &Range<usize>) -> Value {
    let line_start = text[..range.start].rfind('\n').map_or(0, |p| p + 1);
    let line_end = text[range.start..]
        .find('\n')
        .map_or(text.len(), |p| range.start + p);
    let column = |at: usize| text[line_start..at.min(line_end)].encode_utf16().count();
    json!({
        "line": text[..range.start].matches('\n').count(),
        "from": column(range.start),
        "to": column(range.end),
    })
}

/// What the window shows: every bundle with its languages, and its keys in the order they are
/// written, each with its text and place in each language that has it.
pub fn view(project: &Path, files: &dyn Files) -> Value {
    let bundles: Vec<Value> = find(project)
        .into_iter()
        .map(|bundle| {
            let mut order: Vec<String> = Vec::new();
            let mut keys: BTreeMap<String, Vec<Value>> = BTreeMap::new();
            for (column, file) in bundle.files.iter().enumerate() {
                let text = files.text(&file.path).unwrap_or_default();
                for entry in entries(&text) {
                    let cells = keys.entry(entry.key.clone()).or_insert_with(|| {
                        order.push(entry.key.clone());
                        vec![Value::Null; bundle.files.len()]
                    });
                    // Given twice, the later one counts.
                    cells[column] =
                        json!({ "text": entry.value, "at": place(&text, &entry.key_range) });
                }
            }
            let rows: Vec<Value> = order
                .iter()
                .map(|key| json!({ "key": key, "cells": keys[key] }))
                .collect();
            let folder = bundle
                .folder
                .strip_prefix(project)
                .unwrap_or(&bundle.folder);
            json!({
                "id": bundle.folder.join(&bundle.name),
                "name": bundle.name,
                "folder": folder,
                "files": bundle.files.iter()
                    .map(|f| json!({ "path": f.path, "language": f.language }))
                    .collect::<Vec<_>>(),
                "rows": rows,
            })
        })
        .collect();
    json!({ "bundles": bundles })
}

/// What the user changed in the window.
#[derive(Debug, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Change {
    /// The text of `key` in the file at `path`; none takes the key out of it.
    Set {
        bundle: PathBuf,
        path: PathBuf,
        key: String,
        text: Option<String>,
    },
    /// A key more, with its text in the first file.
    Add {
        bundle: PathBuf,
        key: String,
        text: String,
    },
    /// The key taken out of every file.
    Remove { bundle: PathBuf, key: String },
    /// A file for one more language.
    Language { bundle: PathBuf, language: String },
}

/// The change set that makes `change`, for `sdk.applyChanges`.
pub fn change(project: &Path, change: Change, files: &dyn Files) -> Result<Value> {
    let (Change::Set { bundle: id, .. }
    | Change::Add { bundle: id, .. }
    | Change::Remove { bundle: id, .. }
    | Change::Language { bundle: id, .. }) = &change;
    let bundle = find(project)
        .into_iter()
        .find(|bundle| bundle.folder.join(&bundle.name) == *id)
        .ok_or_else(|| Error::new("translations.gone"))?;
    let text_of = |path: &Path| files.text(path).unwrap_or_default();
    let (title, key, changes) = match change {
        Change::Set {
            path, key, text, ..
        } => {
            if !bundle.files.iter().any(|file| file.path == path) {
                return Err(Error::new("translations.gone"));
            }
            let own = text_of(&path);
            let edits = match text {
                Some(text) => {
                    // A new key goes where the file most like it has it.
                    let order: Vec<String> = bundle
                        .files
                        .iter()
                        .filter(|file| file.path != path)
                        .map(|file| entries(&text_of(&file.path)))
                        .find(|all| all.iter().any(|entry| entry.key == key))
                        .map(|all| all.into_iter().map(|entry| entry.key).collect())
                        .unwrap_or_default();
                    vec![set(&own, &key, &text, &order)]
                }
                None => remove(&own, &key),
            };
            ("translations.change.set", key, vec![edit(&path, edits)])
        }
        Change::Add { key, text, .. } => {
            let key = key.trim().to_string();
            if key.is_empty() {
                return Err(Error::new("translations.key-missing"));
            }
            let first = &bundle.files[0].path;
            if bundle
                .files
                .iter()
                .any(|file| entries(&text_of(&file.path)).iter().any(|e| e.key == key))
            {
                return Err(Error::new("translations.key-exists").with("key", key));
            }
            let edits = vec![set(&text_of(first), &key, &text, &[])];
            ("translations.change.add", key, vec![edit(first, edits)])
        }
        Change::Remove { key, .. } => {
            let changes = bundle
                .files
                .iter()
                .map(|file| (&file.path, remove(&text_of(&file.path), &key)))
                .filter(|(_, edits)| !edits.is_empty())
                .map(|(path, edits)| edit(path, edits))
                .collect();
            ("translations.change.remove", key, changes)
        }
        Change::Language { language, .. } => {
            let language = language.trim().replace('-', "_");
            if !is_language(&language) {
                return Err(Error::new("translations.language-invalid").with("language", language));
            }
            if bundle.files.iter().any(|file| file.language == language) {
                return Err(Error::new("translations.language-exists").with("language", language));
            }
            let path = bundle
                .folder
                .join(format!("{}_{language}.properties", bundle.name));
            let create = json!({ "path": path, "kind": "create", "text": "" });
            ("translations.change.language", language, vec![create])
        }
    };
    Ok(json!({ "title": title, "titleParams": { "name": key }, "changes": changes }))
}

fn edit(path: &Path, edits: Vec<Value>) -> Value {
    json!({ "path": path, "kind": "edit", "edits": edits })
}

/// Whether what is not ASCII is written as `\uXXXX` in `text`.
fn escapes(text: &str) -> bool {
    text.is_ascii() && text.contains("\\u")
}

/// The edit that gives `key` the text `value`; a key not there yet goes beside the one next to
/// it in `order`.
fn set(text: &str, key: &str, value: &str, order: &[String]) -> Value {
    let all = entries(text);
    let written = escape_value(value, escapes(text));
    // Given twice, the later one counts.
    if let Some(entry) = all.iter().rev().find(|entry| entry.key == key) {
        let Range { start, end } = entry.value_range.clone();
        // A key alone on its line has no separator yet.
        let lead = if entry.separated { "" } else { "=" };
        return json!({ "start": start, "end": end, "old": &text[start..end], "text": format!("{lead}{written}") });
    }
    let line = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let spaced = all
        .first()
        .is_some_and(|entry| text[entry.key_range.end..].starts_with(" = "));
    let property = format!(
        "{}{}{written}",
        escape_key(key, escapes(text)),
        if spaced { " = " } else { "=" }
    );
    let there = |other: &String| all.iter().rev().find(|entry| entry.key == *other);
    let at = order.iter().position(|other| other == key);
    let before = at.and_then(|at| order[..at].iter().rev().find_map(there));
    let after = at.and_then(|at| order[at + 1..].iter().find_map(there));
    let (at, new) = match (before, after) {
        (Some(entry), _) => (entry.value_range.end, format!("{line}{property}")),
        (None, Some(entry)) => {
            let start = text[..entry.key_range.start]
                .rfind('\n')
                .map_or(0, |p| p + 1);
            (start, format!("{property}{line}"))
        }
        (None, None) if text.is_empty() || text.ends_with('\n') => {
            (text.len(), format!("{property}{line}"))
        }
        (None, None) => (text.len(), format!("{line}{property}{line}")),
    };
    json!({ "start": at, "end": at, "old": "", "text": new })
}

/// The edits that take the lines of `key` out.
fn remove(text: &str, key: &str) -> Vec<Value> {
    entries(text)
        .into_iter()
        .filter(|entry| entry.key == key)
        .map(|entry| {
            let start = text[..entry.key_range.start]
                .rfind('\n')
                .map_or(0, |p| p + 1);
            let end = text[entry.value_range.end..]
                .find('\n')
                .map_or(text.len(), |p| entry.value_range.end + p + 1);
            json!({ "start": start, "end": end, "old": &text[start..end], "text": "" })
        })
        .collect()
}

/// A key named in code: where it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Named {
    range: Range<usize>,
    /// Surely a key, rather than some text that may be one.
    sure: bool,
}

/// What a call that takes a key is named in front of its first argument.
const CALLS: [&str; 5] = [
    "getMessage(",
    "getString(",
    "message(",
    "msg(",
    "translate(",
];

/// The key written at `offset` of `text`: in a page `#{key}` or `#{key(…)}`, in other code a
/// string, whole or as the `{key}` of a constraint's message.
fn named(path: &Path, text: &str, offset: usize) -> Option<Named> {
    if offset > text.len() || !text.is_char_boundary(offset) {
        return None;
    }
    let line = text[..offset].rfind('\n').map_or(0, |p| p + 1);
    let line_end = text[offset..].find('\n').map_or(text.len(), |p| offset + p);
    let is_key = |c: char| c.is_alphanumeric() || matches!(c, '.' | '_' | '-');
    let end = offset
        + text[offset..line_end]
            .find(|c| !is_key(c))
            .unwrap_or(line_end - offset);
    let start = text[line..offset].rfind(|c| !is_key(c)).map_or(line, |p| {
        p + line + text[line + p..].chars().next().map_or(1, char::len_utf8)
    });
    let before = &text[line..start];
    if path
        .extension()
        .is_some_and(|extension| extension == "html" || extension == "htm")
    {
        return before.ends_with("#{").then_some(Named {
            range: start..end,
            sure: true,
        });
    }
    let after = &text[end..line_end];
    if let Some(before) = before.strip_suffix("\"{") {
        // `@NotNull(message = "{key}")`
        return before.trim_end().ends_with('=').then_some(Named {
            range: start..end,
            sure: true,
        });
    }
    let before = before.strip_suffix('"')?;
    let sure = CALLS.iter().any(|call| before.trim_end().ends_with(call));
    (sure || after.starts_with('"')).then_some(Named {
        range: start..end,
        sure,
    })
}

/// The keys of `project` with where each is given: file and entry.
fn all(project: &Path, files: &dyn Files) -> Vec<(Translation, Entry)> {
    find(project)
        .into_iter()
        .flat_map(|bundle| bundle.files)
        .flat_map(|file| {
            let text = files.text(&file.path).unwrap_or_default();
            entries(&text)
                .into_iter()
                .map(|entry| (file.clone(), entry))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// `completion`, `definition` and `hover` of the language service for code naming a key.
pub fn in_code(
    project: Option<&Path>,
    method: &str,
    path: &Path,
    text: &str,
    offset: usize,
    files: &dyn Files,
) -> Value {
    let none = match method {
        "completion" => json!({ "items": [] }),
        "definition" => json!([]),
        _ => Value::Null,
    };
    let (Some(project), Some(named)) = (project, named(path, text, offset)) else {
        return none;
    };
    let Range { start, end } = named.range;
    if method == "completion" {
        if !named.sure {
            return none;
        }
        let mut seen = HashSet::new();
        let items: Vec<Value> = all(project, files)
            .into_iter()
            .filter(|(_, entry)| seen.insert(entry.key.clone()))
            .map(|(_, entry)| {
                json!({ "label": entry.key, "kind": "constant", "detail": short(&entry.value),
                    "start": start, "end": offset })
            })
            .collect();
        return json!({ "items": items });
    }
    let key = &text[start..end];
    if key.is_empty() {
        return none;
    }
    let given: Vec<_> = all(project, files)
        .into_iter()
        .filter(|(_, entry)| entry.key == key)
        .collect();
    if given.is_empty() {
        return none;
    }
    if method == "definition" {
        let places: Vec<Value> = given
            .iter()
            .map(|(file, entry)| {
                json!({ "path": file.path, "start": entry.key_range.start, "end": entry.key_range.end })
            })
            .collect();
        return json!(places);
    }
    let lines: BTreeSet<String> = given
        .iter()
        .map(|(file, entry)| {
            let language = if file.language.is_empty() {
                "–"
            } else {
                &file.language
            };
            format!("- `{language}` {}", plain(&short(&entry.value)))
        })
        .collect();
    let lines: Vec<String> = lines.into_iter().collect();
    json!({ "markdown": lines.join("\n"), "start": start, "end": end })
}

/// The first line of `value`, not too long.
fn short(value: &str) -> String {
    let line = value.lines().next().unwrap_or_default();
    let mut text: String = line.chars().take(80).collect();
    if text.len() < value.len() {
        text.push('…');
    }
    text
}

/// `text` as Markdown shows it as it is.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
#[path = "bundles_test.rs"]
mod tests;
