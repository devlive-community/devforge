//! Files that list what a tool leaves out, such as `.gitignore`: what the rule being written can
//! name, the files and folders there are and the endings of files. Plugins answer `completion` of
//! their language service with [`answer`].

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

/// Where a rule without a `/` finds files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// In every folder, as Git has it.
    Everywhere,
    /// Only beside the file with the rules, as Docker has it.
    Beside,
}

/// How many are offered at most.
const MOST: usize = 500;
/// How many folders are looked through for `**` and the endings of files.
const MOST_FOLDERS: usize = 2_000;

/// The files and folders in `folder`, with whether each is a folder. Git's own is left out:
/// no rule is about it.
fn entries(folder: &Path) -> Vec<(String, bool)> {
    let found = fs::read_dir(folder).into_iter().flatten().flatten();
    found
        .filter_map(|entry| {
            // Git takes a link to a folder for a file.
            let is_folder = entry.file_type().ok()?.is_dir();
            Some((entry.file_name().into_string().ok()?, is_folder))
        })
        .filter(|(name, _)| name != ".git")
        .collect()
}

fn folders(folder: &Path) -> impl Iterator<Item = PathBuf> {
    entries(folder)
        .into_iter()
        .filter(|(_, is_folder)| *is_folder)
        .map(move |(name, _)| folder.join(name))
}

/// `folder` and those in it, the nearest first.
fn all_folders(folder: &Path) -> Vec<PathBuf> {
    let mut left = VecDeque::from([folder.to_path_buf()]);
    let mut found = Vec::new();
    while let Some(folder) = left.pop_front() {
        left.extend(folders(&folder));
        found.push(folder);
        if found.len() == MOST_FOLDERS {
            break;
        }
    }
    found
}

/// `name` as a rule writes it, so that none of its signs has a meaning.
fn written(name: &str, starts: bool) -> String {
    let mut written = String::new();
    for (at, c) in name.char_indices() {
        let first = at == 0 && starts && matches!(c, '#' | '!');
        let last = c == ' ' && at + 1 == name.len();
        if first || last || matches!(c, '*' | '?' | '[' | '\\') {
            written.push('\\');
        }
        written.push(c);
    }
    written
}

/// The part of a rule for a folder, as the folder is called.
fn plain(part: &str) -> String {
    let mut plain = String::new();
    let mut chars = part.chars();
    while let Some(c) = chars.next() {
        plain.extend(if c == '\\' { chars.next() } else { Some(c) });
    }
    plain
}

/// The folders that `parts` of a rule lead to from `base`.
fn reached(base: &Path, parts: &[&str]) -> Vec<PathBuf> {
    let mut reached = vec![base.to_path_buf()];
    for part in parts {
        reached = match *part {
            "" => reached,
            "**" => reached.iter().flat_map(|dir| all_folders(dir)).collect(),
            "." | ".." => Vec::new(),
            part if part.contains(['*', '?', '[']) && !part.contains('\\') => {
                reached.iter().flat_map(|dir| folders(dir)).collect()
            }
            part => reached.iter().map(|dir| dir.join(plain(part))).collect(),
        };
        reached.truncate(MOST_FOLDERS);
    }
    reached
}

/// The endings of the files in `folders`, with how many files have each.
fn endings(folders: &[PathBuf]) -> BTreeMap<String, usize> {
    let mut found = BTreeMap::new();
    for folder in folders {
        for (name, is_folder) in entries(folder) {
            let ending = Path::new(&name).extension().and_then(|e| e.to_str());
            if let Some(ending) = ending.filter(|e| !is_folder && !e.is_empty()) {
                *found.entry(ending.to_string()).or_default() += 1;
            }
        }
    }
    found
}

#[derive(Debug, Deserialize)]
struct Args {
    path: PathBuf,
    text: String,
    offset: usize,
}

/// The answer to `completion` with `args`.
pub fn answer(args: Value, reach: Reach) -> Result<Value> {
    let Args { path, text, offset } = serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
    Ok(json!({ "items": complete(&path, &text, offset, reach) }))
}

/// What can be written at `offset` of the file at `path` with `text`.
fn complete(path: &Path, text: &str, offset: usize, reach: Reach) -> Vec<Value> {
    let (Some(before), Some(base)) = (text.get(..offset), path.parent()) else {
        return Vec::new();
    };
    let line = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
    if line.starts_with('#') {
        return Vec::new();
    }
    let rule = line.strip_prefix('!').unwrap_or(line);
    let mut parts: Vec<&str> = rule.split('/').collect();
    let begun = parts.pop().unwrap_or_default();
    let start = offset - begun.len();
    let item = |label: &str, kind: &str, insert: String, detail: Option<String>| {
        json!({
            "label": label, "kind": kind, "insert": insert, "detail": detail,
            "start": start, "end": offset,
        })
    };
    if begun.starts_with("*.") {
        let folders = if parts.is_empty() && reach == Reach::Everywhere {
            all_folders(base)
        } else {
            reached(base, &parts)
        };
        let found = endings(&folders).into_iter().take(MOST);
        return found
            .map(|(ending, count)| {
                let rule = format!("*.{ending}");
                item(&rule, "file", rule.clone(), Some(count.to_string()))
            })
            .collect();
    }
    // What another line leaves out already is not offered again.
    let number = before.matches('\n').count();
    let others: BTreeSet<&str> = text
        .lines()
        .enumerate()
        .filter(|(at, _)| *at != number)
        .map(|(_, line)| line.trim_end())
        .collect();
    let kept = &line[..line.len() - begun.len()];
    let found: BTreeSet<(bool, String)> = reached(base, &parts)
        .iter()
        .flat_map(|folder| entries(folder))
        .map(|(name, is_folder)| (!is_folder, name))
        .collect();
    found
        .into_iter()
        .filter_map(|(is_file, name)| {
            let end = if is_file { "" } else { "/" };
            let insert = written(&name, kept.is_empty()) + end;
            let rule = format!("{kept}{insert}");
            let kind = if is_file { "file" } else { "folder" };
            (!others.contains(rule.as_str()))
                .then(|| item(&format!("{name}{end}"), kind, insert, None))
        })
        .take(MOST)
        .collect()
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
