//! Where links lead: the files and headings they name, those that are not there, and those a
//! link being written may name.

use std::fs;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};

use crate::document::{headings, ids, lines, links, without_code};

/// The largest document read for its headings.
const LARGEST: u64 = 2 * 1024 * 1024;
/// The most entries of a folder offered.
const MOST: usize = 500;

/// `text` with its `%20` and the like as what they stand for.
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .filter(|_| bytes[at] == b'%')
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(hex.unwrap_or(bytes[at]));
        at += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

fn is_markdown(path: &Path) -> bool {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    ["md", "markdown"]
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
}

/// `folder` and `relative` without `.` and `..`, which a link may go through folders that are
/// not there with.
fn joined(folder: &Path, relative: &str) -> PathBuf {
    let mut out = folder.to_path_buf();
    for part in Path::new(relative).components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
            _ => {}
        }
    }
    out
}

/// The file or folder at `path`, or the document a site makes a page of that name from.
fn existing(path: &Path) -> Option<PathBuf> {
    if path.exists() {
        return Some(path.to_path_buf());
    }
    let page = match path.extension().and_then(|e| e.to_str()) {
        Some("html" | "htm") => path.with_extension("md"),
        Some(_) => return None,
        None => path.with_extension("md"),
    };
    page.exists().then_some(page)
}

/// What a link's target leads to.
enum Leads {
    /// Elsewhere, or where cannot be told.
    Unknown,
    /// To nothing.
    Nowhere,
    /// To this file, or to the document itself when `None`.
    To(Option<PathBuf>),
}

fn leads(document: &Path, target: &str) -> Leads {
    let scheme = target
        .split_once(':')
        .is_some_and(|(scheme, _)| !scheme.is_empty() && !scheme.contains(['/', '#', '?', '.']));
    // Those of a template are filled in later.
    let template = ["{{", "{%", "${", "<%"]
        .iter()
        .any(|sign| target.contains(sign));
    if scheme || template || target.starts_with("//") || target.contains('\\') {
        return Leads::Unknown;
    }
    let path = decoded(target.split(['#', '?']).next().unwrap_or(""));
    if path.is_empty() {
        return Leads::To(None);
    }
    let Some(folder) = document.parent() else {
        return Leads::Unknown;
    };
    if path.starts_with('/') {
        // From the root of a project or a site, which may be any folder above.
        return folder
            .ancestors()
            .filter(|above| above.parent().is_some())
            .find_map(|above| existing(&joined(above, &path)))
            .map_or(Leads::Unknown, |found| Leads::To(Some(found)));
    }
    existing(&joined(folder, &path)).map_or(Leads::Nowhere, |found| Leads::To(Some(found)))
}

fn read(path: &Path) -> Option<String> {
    let small = fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= LARGEST);
    small.then(|| fs::read_to_string(path).ok()).flatten()
}

fn has_name(text: &str, name: &str) -> bool {
    let wanted = decoded(name).to_lowercase();
    // The top of the page.
    wanted.is_empty()
        || wanted == "top"
        || headings(text)
            .iter()
            .any(|h| h.name.to_lowercase() == wanted)
        || ids(text).iter().any(|id| id.to_lowercase() == wanted)
}

/// A link that leads nowhere: where it is written, and which text says why, about what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    pub span: Range<usize>,
    pub key: &'static str,
    pub name: &'static str,
    pub about: String,
}

/// The links of the document at `path` that lead nowhere.
pub fn broken(path: &Path, text: &str) -> Vec<Broken> {
    let mut found = Vec::new();
    for span in links(text) {
        let target = &text[span.clone()];
        let (file, name) = match leads(path, target) {
            Leads::Unknown => continue,
            Leads::Nowhere => {
                let about = target.split(['#', '?']).next().unwrap_or(target);
                found.push(Broken {
                    span,
                    key: "finding.file",
                    name: "path",
                    about: decoded(about),
                });
                continue;
            }
            Leads::To(file) => (file, target.split_once('#').map(|(_, name)| name)),
        };
        let Some(name) = name else { continue };
        let there = match &file {
            None => has_name(text, name),
            Some(file) if is_markdown(file) => read(file).is_none_or(|text| has_name(&text, name)),
            Some(_) => true,
        };
        if !there {
            found.push(Broken {
                span,
                key: "finding.heading",
                name: "name",
                about: decoded(name),
            });
        }
    }
    found.sort_by_key(|broken| broken.span.start);
    found
}

/// A name as a link has it.
fn encoded(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '#' => out.push_str("%23"),
            '%' => out.push_str("%25"),
            '?' => out.push_str("%3F"),
            c => out.push(c),
        }
    }
    out
}

/// The part of a link's target written before `offset`; `None` when no link is there.
fn begun(text: &str, offset: usize) -> Option<&str> {
    let line = lines(text)
        .into_iter()
        .find(|line| line.start <= offset && offset <= line.end())?;
    let before = line.text.get(..offset - line.start)?;
    let shown = without_code(before);
    // A code span that is still open.
    if shown.contains('`') {
        return None;
    }
    let open = shown.rfind("](").map(|at| at + 2);
    let reference = (shown.starts_with('[') && !shown.starts_with("[^"))
        .then(|| shown.find("]: ").map(|at| at + 3))
        .flatten();
    let target = &before[open.or(reference)?..];
    let ended = target.contains([')', ' ', '<', '"', ':']);
    (!ended).then_some(target)
}

/// The files, or behind a `#` the headings, that the link being written at `offset` may name.
pub fn complete(path: &Path, text: &str, offset: usize) -> Vec<Value> {
    let Some(target) = begun(text, offset) else {
        return Vec::new();
    };
    if let Some((_, name)) = target.split_once('#') {
        let other = match leads(path, target) {
            Leads::To(None) => None,
            Leads::To(Some(file)) if is_markdown(&file) => read(&file),
            _ => return Vec::new(),
        };
        return headings(other.as_deref().unwrap_or(text))
            .into_iter()
            .map(|heading| {
                json!({
                    "label": heading.name, "kind": "reference", "insert": heading.name,
                    "detail": heading.text, "start": offset - name.len(), "end": offset,
                })
            })
            .collect();
    }
    let (folder, begun) = target.rsplit_once('/').unwrap_or(("", target));
    if target.starts_with('/') {
        return Vec::new();
    }
    let Some(entries) = path
        .parent()
        .and_then(|parent| fs::read_dir(joined(parent, &decoded(folder))).ok())
    else {
        return Vec::new();
    };
    let mut names: Vec<(bool, String)> = entries
        .flatten()
        .filter(|entry| entry.path() != path)
        .filter_map(|entry| Some((entry.path().is_dir(), entry.file_name().into_string().ok()?)))
        .filter(|(_, name)| !name.starts_with('.') || begun.starts_with('.'))
        .collect();
    names.sort();
    names
        .into_iter()
        .take(MOST)
        .map(|(is_folder, name)| {
            let end = if is_folder { "/" } else { "" };
            json!({
                "label": format!("{name}{end}"),
                "kind": if is_folder { "folder" } else { "file" },
                "insert": format!("{}{end}", encoded(&name)),
                "start": offset - begun.len(), "end": offset,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "places_test.rs"]
mod tests;
