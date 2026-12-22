//! The choices the run configuration form offers (`choices` of the implementation `run`):
//!
//! - `mainClass`: the classes in the main sources of the project's Java modules that declare
//!   a `main` method, by their full name, with their module;
//! - `module`: the project's Java modules;
//! - `jdk`: the JDKs on this machine, by folder, with their vendor and version.
//!
//! It also makes the application configuration of a source being edited (see [`produce`]), and says which
//! of its lines run it (see [`places`]).

use std::collections::{BTreeSet, VecDeque};
use std::path::Path;

use serde_json::{Value, json};

use crate::detect::FoundJdk;
use crate::run::local;

/// Source files looked at, at most, for main classes.
const MAX_FILES: usize = 20_000;
/// Source files above this size are skipped.
const MAX_BYTES: u64 = 1 << 20;

/// The Java modules of `model` (`workspace/get`'s `project`), by name.
pub fn modules(model: &Value) -> Vec<Value> {
    model["modules"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, module)| module["kind"] == "java")
        .map(|(name, _)| json!({ "value": name }))
        .collect()
}

/// The main classes in the main sources of the Java modules of `model`, sorted by name.
pub fn main_classes(model: &Value) -> Vec<Value> {
    let mut found: BTreeSet<(String, String)> = BTreeSet::new();
    let mut budget = MAX_FILES;
    for (name, module) in model["modules"].as_object().into_iter().flatten() {
        if module["kind"] != "java" {
            continue;
        }
        for content in module["contentRoots"].as_array().into_iter().flatten() {
            for root in content["sourceRoots"].as_array().into_iter().flatten() {
                if root["kind"] != "main" {
                    continue;
                }
                let Some(dir) = root["path"].as_str().and_then(local) else {
                    continue;
                };
                for class in mains_under(&dir, &mut budget) {
                    found.insert((class, name.clone()));
                }
            }
        }
    }
    found
        .into_iter()
        .map(|(class, module)| json!({ "value": class, "detail": module }))
        .collect()
}

/// The full names of the classes under source folder `dir` that declare a main method.
fn mains_under(dir: &Path, budget: &mut usize) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = VecDeque::from([dir.to_path_buf()]);
    while let Some(folder) = pending.pop_front() {
        let Ok(listing) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in listing.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push_back(path);
                continue;
            }
            let Some(stem) = path
                .extension()
                .filter(|e| *e == "java")
                .and(path.file_stem())
                .and_then(|s| s.to_str())
            else {
                continue;
            };
            if *budget == 0 {
                return found;
            }
            *budget -= 1;
            if entry.metadata().map(|m| m.len()).unwrap_or(u64::MAX) > MAX_BYTES {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if declares_main(&text) {
                found.push(match package_of(&text) {
                    Some(package) => format!("{package}.{stem}"),
                    None => stem.to_string(),
                });
            }
        }
    }
    found
}

/// An application configuration for the Java source at `path` (its text `text`) when it
/// declares a main method: named after the class, running it (`produce` of the
/// implementation `run`). The module is left to be found from the class.
pub fn produce(path: &Path, text: &str) -> Option<Value> {
    if path.extension().is_none_or(|e| e != "java") || !declares_main(text) {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    let class = match package_of(text) {
        Some(package) => format!("{package}.{stem}"),
        None => stem.to_string(),
    };
    Some(json!({ "name": stem, "options": { "mainClass": class } }))
}

/// The lines (counted from 0) of the Java source at `path` that run it: its class's and its main
/// method's; none when it declares no main method.
pub fn places(path: &Path, text: &str) -> Vec<Value> {
    let code = without_comments(text);
    let (Some(stem), Some(main)) = (
        path.file_stem()
            .and_then(|s| s.to_str())
            .filter(|_| path.extension().is_some_and(|e| e == "java")),
        main_at(&code),
    ) else {
        return Vec::new();
    };
    let line_of = |at: usize| code[..at].matches('\n').count();
    let mut lines = vec![line_of(main)];
    lines.extend(class_at(&code, stem).map(line_of));
    lines.sort_unstable();
    lines.dedup();
    lines
        .into_iter()
        .map(|line| json!({ "line": line, "name": stem }))
        .collect()
}

/// Where `code` (without comments) declares the class `name`.
fn class_at(code: &str, name: &str) -> Option<usize> {
    ["class", "interface", "enum", "record"]
        .iter()
        .flat_map(|keyword| code.match_indices(keyword))
        .find(|(at, keyword)| {
            let rest = &code[at + keyword.len()..];
            code[..*at]
                .chars()
                .next_back()
                .is_none_or(|c| !is_word(c) && c != '.')
                && rest.starts_with(char::is_whitespace)
                && rest
                    .trim_start()
                    .strip_prefix(name)
                    .is_some_and(|after| !after.starts_with(is_word))
        })
        .map(|(at, _)| at)
}

/// Whether a Java source declares a main method: `static void main(String…)`, or an instance
/// `void main(` as later Javas allow.
pub fn declares_main(text: &str) -> bool {
    main_at(&without_comments(text)).is_some()
}

/// Where `code` (without comments) declares its main method.
fn main_at(code: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(offset) = code[from..].find("void") {
        let at = from + offset;
        let before = &code[..at];
        let tail = &code[at + 4..];
        let word_start = before.chars().next_back().is_none_or(|c| !is_word(c));
        let word_end = tail.starts_with(char::is_whitespace);
        if word_start
            && word_end
            && let Some(args) = tail.trim_start().strip_prefix("main")
            && args.trim_start().starts_with('(')
        {
            return Some(at);
        }
        from = at + 4;
    }
    None
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The package a Java source declares.
pub fn package_of(text: &str) -> Option<String> {
    let code = without_comments(text);
    let rest = code.trim_start();
    let rest = skip_annotations(rest);
    let declaration = rest.strip_prefix("package")?;
    if !declaration.starts_with(char::is_whitespace) {
        return None;
    }
    let name: String = declaration
        .split(';')
        .next()?
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    (!name.is_empty()).then_some(name)
}

/// `text` after the annotations it starts with (`@Deprecated package a;`).
fn skip_annotations(mut text: &str) -> &str {
    while let Some(rest) = text.strip_prefix('@') {
        let name_end = rest
            .find(|c: char| !is_word(c) && c != '.')
            .unwrap_or(rest.len());
        let mut after = rest[name_end..].trim_start();
        if after.starts_with('(') {
            let mut depth = 0;
            let mut end = after.len();
            for (i, c) in after.char_indices() {
                match c {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            after = &after[end..];
        }
        text = after.trim_start();
    }
    text
}

/// `text` with its comments blanked out and its string and character literals emptied, so
/// neither is taken for code; its lines stay where they were.
fn without_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                for next in chars.by_ref() {
                    if next == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for next in chars.by_ref() {
                    if last == '*' && next == '/' {
                        break;
                    }
                    if next == '\n' {
                        out.push('\n');
                    }
                    last = next;
                }
                out.push(' ');
            }
            '"' | '\'' => {
                out.push(c);
                let mut escaped = false;
                for next in chars.by_ref() {
                    if escaped {
                        escaped = false;
                        if next == '\n' {
                            out.push('\n');
                        }
                    } else if next == '\\' {
                        escaped = true;
                    } else if next == c || next == '\n' {
                        out.push(next);
                        break;
                    }
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// The JDKs `found` on this machine.
pub fn jdks(found: &[FoundJdk]) -> Vec<Value> {
    found
        .iter()
        .map(|jdk| {
            let detail = match &jdk.vendor {
                Some(vendor) => format!("{vendor} {}", jdk.version),
                None => jdk.version.clone(),
            };
            json!({ "value": jdk.home.display().to_string(), "detail": detail })
        })
        .collect()
}

#[cfg(test)]
#[path = "choices_test.rs"]
mod tests;
