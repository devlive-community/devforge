//! The translations of a project: files that differ only in their language are one [`Bundle`].
//! `.properties` files have it at the end of their name, `messages.properties` and
//! `messages_zh_CN.properties`; JSON and YAML files there too, or as their whole name,
//! `locales/en.json`, or that of their folder, `locales/en/common.json`. What the Translations window shows and changes, and what code that names a key
//! completes, leads to and shows about it (the language service `translations`).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_properties_ide::Entry;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::texts::{File, Format, Refused};
use crate::usages::{self, named};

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
/// Folders whose JSON and YAML files are translations when they are named after a language.
const FOLDERS: [&str; 10] = [
    "i18n",
    "l10n",
    "lang",
    "langs",
    "language",
    "languages",
    "locale",
    "locales",
    "messages",
    "translations",
];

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
    pub format: Format,
    /// The one without a language first, or the English one.
    pub files: Vec<Translation>,
    /// What stands before and after the language in the paths of the files.
    around: (String, String),
}

impl Bundle {
    /// What the window calls it by.
    fn id(&self) -> PathBuf {
        self.folder.join(&self.name)
    }

    /// Whether a new language is written with `-`, as most of the others are.
    fn hyphens(&self) -> bool {
        self.format != Format::Properties && !self.files.iter().any(|f| f.language.contains('_'))
    }
}

/// `file` of a bundle in `format`, whose text is `text`.
fn read<'a>(format: Format, file: &'a Translation, text: &'a str) -> File<'a> {
    File {
        format,
        language: &file.language,
        text,
    }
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

/// Whether a JSON or YAML file or folder of this name is one language's: `en`, `zh-CN`, `pt-br`.
fn names_language(name: &str) -> bool {
    let name = name.replace('-', "_");
    // Three letters are a word more often than a language.
    let short = name
        .split('_')
        .next()
        .is_some_and(|l| l.len() == 2 || l == "fil");
    let region = name.rsplit_once('_').is_some_and(|(language, region)| {
        is_language(language)
            && region.bytes().all(|b| b.is_ascii_lowercase())
            && (region.len() == 2 || region.len() == 4)
    });
    short && (is_language(&name) || region)
}

fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

/// Calls `found` with every file of `project` that is not in a folder passed over.
pub(crate) fn walk(project: &Path, found: &mut dyn FnMut(PathBuf)) {
    let mut left = vec![project.to_path_buf()];
    let mut seen = 0;
    while let Some(folder) = left.pop() {
        seen += 1;
        if seen > MOST_FOLDERS {
            break;
        }
        let entries = std::fs::read_dir(&folder).into_iter().flatten();
        for entry in entries.filter_map(|entry| entry.ok()) {
            let name = entry.file_name();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                let name = name.to_string_lossy();
                if !name.starts_with('.') && !PASSED_OVER.contains(&&*name) {
                    left.push(entry.path());
                }
            } else {
                found(entry.path());
            }
        }
    }
}

/// Where a file belongs: its bundle's folder and name, its language, whether one language alone
/// is enough, and what is around the language in its path.
struct Place {
    folder: PathBuf,
    name: String,
    language: String,
    alone: bool,
    around: (String, String),
}

fn place_of(path: &Path, format: Format) -> Option<Place> {
    let folder = path.parent()?;
    let stem = path.file_stem()?.to_str()?;
    let end = format!(".{}", path.extension()?.to_str()?);
    let before = |folder: &Path, name: &str| folder.join(name).to_string_lossy().into_owned();
    if format == Format::Properties {
        let (base, language) = split(stem);
        return Some(Place {
            folder: folder.to_path_buf(),
            name: base.to_string(),
            language: language.to_string(),
            alone: KNOWN.contains(&base),
            around: (before(folder, &format!("{base}_")), end),
        });
    }
    let known = |folder: &Path| FOLDERS.contains(&file_name(folder).to_lowercase().as_str());
    if names_language(stem) {
        return known(folder).then(|| Place {
            folder: folder.parent().unwrap_or(folder).to_path_buf(),
            name: file_name(folder).to_string(),
            language: stem.to_string(),
            alone: true,
            around: (before(folder, ""), end),
        });
    }
    let outer = folder.parent().unwrap_or(folder);
    if names_language(file_name(folder)) && known(outer) {
        let after = Path::new("").join(path.file_name()?);
        return Some(Place {
            folder: outer.to_path_buf(),
            name: stem.to_string(),
            language: file_name(folder).to_string(),
            alone: true,
            around: (
                before(outer, ""),
                format!("{}{}", std::path::MAIN_SEPARATOR, after.display()),
            ),
        });
    }
    let mut cuts = stem.match_indices(['.', '_']).filter(|(at, _)| *at > 0);
    let (at, _) = cuts.find(|(at, _)| names_language(&stem[at + 1..]))?;
    let base = &stem[..at];
    (known(folder) || KNOWN.contains(&base) || FOLDERS.contains(&base)).then(|| Place {
        folder: folder.to_path_buf(),
        name: base.to_string(),
        language: stem[at + 1..].to_string(),
        alone: known(folder),
        around: (before(folder, &stem[..=at]), end),
    })
}

/// The bundles under `project`, in the order of their paths.
pub fn find(project: &Path) -> Vec<Bundle> {
    let mut groups: BTreeMap<(PathBuf, String, Format), (Bundle, bool)> = BTreeMap::new();
    walk(project, &mut |path| {
        let Some(format) = Format::of(&path) else {
            return;
        };
        let Some(place) = place_of(&path, format) else {
            return;
        };
        let key = (place.folder.clone(), place.name.clone(), format);
        let (bundle, alone) = groups.entry(key).or_insert_with(|| {
            let bundle = Bundle {
                folder: place.folder,
                name: place.name,
                format,
                files: Vec::new(),
                around: place.around,
            };
            (bundle, false)
        });
        *alone |= place.alone;
        bundle.files.push(Translation {
            path,
            language: place.language,
        });
    });
    groups
        .into_values()
        .filter(|(bundle, alone)| bundle.files.len() > 1 || *alone)
        .map(|(mut bundle, _)| {
            bundle.files.sort_by_cached_key(|file| {
                let first = file.language.is_empty() || file.language.starts_with("en");
                let first =
                    first && (bundle.format != Format::Properties || file.language.is_empty());
                (!first, file.language.clone(), file.path.clone())
            });
            bundle
        })
        .collect()
}

/// Zero-based line and UTF-16 columns of bytes `range` of `text`.
pub(crate) fn place(text: &str, range: &Range<usize>) -> Value {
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
                for entry in read(bundle.format, file, &text).entries() {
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
                "id": bundle.id(),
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
    /// The key called `to` in every file, and in the code that surely names it if `code`.
    Rename {
        bundle: PathBuf,
        key: String,
        to: String,
        code: bool,
    },
    /// The key taken out of every file.
    Remove { bundle: PathBuf, key: String },
    /// A file for one more language.
    Language { bundle: PathBuf, language: String },
}

/// What could not be done to the file at `path`.
fn refused(path: &Path, refused: Refused) -> Error {
    match refused {
        Refused::Broken => {
            Error::new("translations.unreadable").with("path", file_name(path).to_string())
        }
        Refused::Taken(key) => Error::new("translations.key-taken").with("key", key),
    }
}

/// The change set that makes `change`, for `sdk.applyChanges`.
pub fn change(project: &Path, change: Change, files: &dyn Files) -> Result<Value> {
    let (Change::Set { bundle: id, .. }
    | Change::Add { bundle: id, .. }
    | Change::Rename { bundle: id, .. }
    | Change::Remove { bundle: id, .. }
    | Change::Language { bundle: id, .. }) = &change;
    let bundle = find(project)
        .into_iter()
        .find(|bundle| bundle.id() == *id)
        .ok_or_else(|| Error::new("translations.gone"))?;
    let format = bundle.format;
    let texts: Vec<String> = bundle
        .files
        .iter()
        .map(|file| files.text(&file.path).unwrap_or_default())
        .collect();
    let all: Vec<File<'_>> = bundle
        .files
        .iter()
        .zip(&texts)
        .map(|(file, text)| read(format, file, text))
        .collect();
    let has = |key: &str| all.iter().any(|f| f.entries().iter().any(|e| e.key == key));
    let flat = all.iter().find_map(File::flat).unwrap_or(false);
    let wanted = |key: &str| {
        let key = key.trim().to_string();
        if key.is_empty() {
            Err(Error::new("translations.key-missing"))
        } else if has(&key) {
            Err(Error::new("translations.key-exists").with("key", key))
        } else {
            Ok(key)
        }
    };
    let (title, key, changes) = match change {
        Change::Set {
            path, key, text, ..
        } => {
            let at = bundle.files.iter().position(|file| file.path == path);
            let own = all[at.ok_or_else(|| Error::new("translations.gone"))?];
            let new = match text {
                Some(text) => {
                    // A new key goes where the file most like it has it.
                    let order: Vec<String> = all
                        .iter()
                        .zip(&bundle.files)
                        .filter(|(_, file)| file.path != path)
                        .map(|(other, _)| other.entries())
                        .find(|all| all.iter().any(|entry| entry.key == key))
                        .map(|all| all.into_iter().map(|entry| entry.key).collect())
                        .unwrap_or_default();
                    let new = own.set(&key, &text, &order, flat);
                    new.map_err(|why| refused(&path, why))?
                }
                None => own.remove(&key).unwrap_or_else(|| own.text.to_string()),
            };
            (
                "translations.change.set",
                key,
                vec![edit(&path, own.text, &new)],
            )
        }
        Change::Add { key, text, .. } => {
            let key = wanted(&key)?;
            let first = &bundle.files[0].path;
            let new = all[0].set(&key, &text, &[], flat);
            let new = new.map_err(|why| refused(first, why))?;
            (
                "translations.change.add",
                key,
                vec![edit(first, all[0].text, &new)],
            )
        }
        Change::Rename { key, to, code, .. } => {
            let to = wanted(&to)?;
            let mut changes = Vec::new();
            for (own, file) in all.iter().zip(&bundle.files) {
                if let Some(new) = own.rename(&key, &to) {
                    let new = new.map_err(|why| refused(&file.path, why))?;
                    changes.push(edit(&file.path, own.text, &new));
                }
            }
            if code {
                changes.extend(usages::renamed(project, &key, &to, files));
            }
            ("translations.change.rename", to, changes)
        }
        Change::Remove { key, .. } => {
            let changes = all
                .iter()
                .zip(&bundle.files)
                .filter_map(|(own, file)| Some(edit(&file.path, own.text, &own.remove(&key)?)))
                .collect();
            ("translations.change.remove", key, changes)
        }
        Change::Language { language, .. } => {
            let given = language.trim().replace('-', "_");
            if !is_language(&given) {
                return Err(Error::new("translations.language-invalid").with("language", given));
            }
            let same = |file: &&Translation| file.language.replace('-', "_") == given;
            if bundle.files.iter().any(|file| same(&file)) {
                return Err(Error::new("translations.language-exists").with("language", given));
            }
            let language = if bundle.hyphens() {
                given.replace('_', "-")
            } else {
                given
            };
            let (before, after) = &bundle.around;
            let path = format!("{before}{language}{after}");
            let text = match format {
                Format::Json => "{}\n".to_string(),
                Format::Yaml if all.iter().any(File::rooted) => format!("{language}:\n"),
                _ => String::new(),
            };
            let create = json!({ "path": path, "kind": "create", "text": text });
            ("translations.change.language", language, vec![create])
        }
    };
    Ok(json!({ "title": title, "titleParams": { "name": key }, "changes": changes }))
}

/// The change of the file at `path` from `old` to `new`: what is between what both start and
/// end with.
fn edit(path: &Path, old: &str, new: &str) -> Value {
    let same = |(a, b): &(char, char)| a == b;
    let start: usize = old
        .chars()
        .zip(new.chars())
        .take_while(same)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let (rest, put) = (&old[start..], &new[start..]);
    let tail: usize = rest
        .chars()
        .rev()
        .zip(put.chars().rev())
        .take_while(same)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let end = old.len() - tail;
    let edit = json!({ "start": start, "end": end, "old": &old[start..end], "text": &put[..put.len() - tail] });
    json!({ "path": path, "kind": "edit", "edits": [edit] })
}

/// The keys of `project` with where each is given: file and entry.
fn all(project: &Path, files: &dyn Files) -> Vec<(Translation, Entry)> {
    find(project)
        .into_iter()
        .flat_map(|bundle| {
            bundle
                .files
                .into_iter()
                .map(move |file| (bundle.format, file))
        })
        .flat_map(|(format, file)| {
            let text = files.text(&file.path).unwrap_or_default();
            read(format, &file, &text)
                .entries()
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

/// What `check` of a file checker answers for the code in `text`: the keys it surely names that
/// no language has.
pub fn check(project: &Path, path: &Path, text: &str, files: &dyn Files) -> Value {
    let named = usages::keys(path, text);
    if named.is_empty() {
        return json!({ "findings": [] });
    }
    let scripts = usages::is_script(path);
    // Code in a script reads other files than Java does.
    let bundles: Vec<Bundle> = find(project)
        .into_iter()
        .filter(|bundle| !scripts || bundle.format != Format::Properties)
        .collect();
    let mut known: BTreeSet<String> = BTreeSet::new();
    for bundle in &bundles {
        for file in &bundle.files {
            let text = files.text(&file.path).unwrap_or_default();
            let entries = read(bundle.format, file, &text).entries();
            for Entry { key, .. } in entries {
                // Some libraries put the file's name in front.
                known.insert(format!("{}.{key}", bundle.name));
                known.insert(key);
            }
        }
    }
    if known.is_empty() {
        return json!({ "findings": [] });
    }
    let there = |key: &str| {
        let more = known
            .range(key.to_string()..)
            .take_while(|k| k.starts_with(key));
        // Itself, what is in it, or its forms: `item_one`, `item_other`.
        more.into_iter()
            .any(|k| matches!(k[key.len()..].chars().next(), None | Some('.' | '_')))
    };
    let findings: Vec<Value> = named
        .into_iter()
        .filter(|range| !there(&text[range.clone()]))
        .map(|range| {
            let start = text[..range.start].rfind('\n').map_or(0, |p| p + 1);
            json!({
                "line": text[..range.start].matches('\n').count() + 1,
                "column": text[start..range.start].chars().count() + 1,
                "length": text[range.clone()].chars().count(),
                "severity": "warning",
                "key": "translations.unknown",
                "params": { "key": &text[range] },
            })
        })
        .collect();
    json!({ "findings": findings })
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
