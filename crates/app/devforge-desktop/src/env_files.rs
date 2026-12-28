//! Files of environment variables a run configuration names (`.env`):
//!
//! ```text
//! # a comment
//! export PORT=8080
//! NAME = "two\nlines"
//! RAW = 'as $it is'
//! URL = http://localhost:${PORT}/   # a comment too
//! ```
//!
//! `${NAME}` stands for a variable given above it, in this file or one before it, else for one
//! of the IDE's own environment; in single quotes it stays as it is. Later files win over
//! earlier ones, and what the configuration itself sets over all of them.

use std::collections::BTreeMap;
use std::path::Path;

use devforge_base::{Error, Result};

/// How deep [`find`] looks for files, and how many it gives.
const DEPTH: usize = 4;
const MOST: usize = 100;
/// Folders that hold no files of the project's own.
const SKIPPED: [&str; 7] = [
    "node_modules",
    "target",
    "build",
    "dist",
    "out",
    "vendor",
    "venv",
];

/// The variables of the files at `paths`, relative to `root` or absolute.
pub fn read(root: &Path, paths: &[String]) -> Result<BTreeMap<String, String>> {
    let mut variables = BTreeMap::new();
    for path in paths {
        let file = root.join(path);
        let text = std::fs::read_to_string(&file).map_err(|error| {
            Error::new("run.env-file.unreadable")
                .with("path", path.clone())
                .with("reason", error.to_string())
        })?;
        parse(&text, &mut variables, &|name| std::env::var(name).ok()).map_err(|line| {
            Error::new("run.env-file.invalid")
                .with("path", path.clone())
                .with("line", line)
        })?;
    }
    Ok(variables)
}

/// Adds the variables of `text` to `variables`; the line, from 1, that is none.
fn parse(
    text: &str,
    variables: &mut BTreeMap<String, String>,
    outside: &dyn Fn(&str) -> Option<String>,
) -> std::result::Result<(), usize> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rest = text;
    let mut line = 1;
    while !rest.is_empty() {
        let end = rest.find('\n').map_or(rest.len(), |at| at + 1);
        let shown = rest[..end].trim();
        if shown.is_empty() || shown.starts_with('#') {
            rest = &rest[end..];
            line += 1;
            continue;
        }
        let (name, _) = rest[..end].split_once('=').ok_or(line)?;
        let after = &rest[name.len() + 1..];
        let name = name.trim();
        let name = name.strip_prefix("export ").map_or(name, str::trim_start);
        let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '-');
        if name.is_empty() || !name.chars().all(word) {
            return Err(line);
        }
        let blank = after.len() - after.trim_start_matches([' ', '\t']).len();
        let value = &after[blank..];
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
        let (value, used) = match quote {
            Some(quote) => {
                let length = closing(&value[1..], quote).ok_or(line)?;
                let inside = &value[1..=length];
                let past = &value[length + 2..];
                let rest_of_line = past.find('\n').map_or(past.len(), |at| at + 1);
                let left = past[..rest_of_line].trim();
                if !left.is_empty() && !left.starts_with('#') {
                    return Err(line);
                }
                let value = if quote == '"' {
                    expand(inside, true, variables, outside)
                } else {
                    inside.to_string()
                };
                (value, length + 2 + rest_of_line)
            }
            None => {
                let length = value.find('\n').map_or(value.len(), |at| at + 1);
                let own = &value[..length];
                let own = own
                    .char_indices()
                    .find(|(at, c)| *c == '#' && (*at == 0 || own[..*at].ends_with([' ', '\t'])))
                    .map_or(own, |(at, _)| &own[..at]);
                (expand(own.trim(), false, variables, outside), length)
            }
        };
        let taken = rest.len() - after.len() + blank + used;
        line += rest[..taken].matches('\n').count();
        rest = &rest[taken..];
        variables.insert(name.to_string(), value);
    }
    Ok(())
}

/// Where in `text` the `quote` that ends it is, those after a backslash not counted.
fn closing(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' && quote == '"' {
            escaped = true;
        } else if c == quote {
            return Some(at);
        }
    }
    None
}

/// `text` with its variables put in and, with `escapes`, what its backslashes stand for.
fn expand(
    text: &str,
    escapes: bool,
    variables: &BTreeMap<String, String>,
    outside: &dyn Fn(&str) -> Option<String>,
) -> String {
    let mut made = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        if c == '\\' && escapes {
            let Some(next) = rest.chars().next() else {
                made.push(c);
                break;
            };
            rest = &rest[next.len_utf8()..];
            match next {
                'n' => made.push('\n'),
                'r' => made.push('\r'),
                't' => made.push('\t'),
                '"' | '\\' | '$' => made.push(next),
                _ => made.extend([c, next]),
            }
        } else if c == '$'
            && let Some((name, after)) = rest.strip_prefix('{').and_then(|r| r.split_once('}'))
        {
            let value = variables.get(name).cloned().or_else(|| outside(name));
            made.push_str(&value.unwrap_or_default());
            rest = after;
        } else {
            made.push(c);
        }
    }
    made
}

/// The files of the project at `root` that look like such files, relative to it.
pub fn find(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    look(root, root, 0, &mut found);
    found.sort_by_key(|path| (path.matches('/').count(), path.clone()));
    found.truncate(MOST);
    found
}

fn look(root: &Path, dir: &Path, depth: usize, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if depth < DEPTH && !name.starts_with('.') && !SKIPPED.contains(&name.as_str()) {
                look(root, &entry.path(), depth + 1, found);
            }
        } else if (name == ".env"
            || name.starts_with(".env.")
            || std::path::Path::new(&name)
                .extension()
                .is_some_and(|e| e == "env"))
            && let Ok(relative) = entry.path().strip_prefix(root)
        {
            found.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}

#[cfg(test)]
#[path = "env_files_test.rs"]
mod tests;
