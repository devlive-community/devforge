//! The Kotlin sources of a project, from the model its build tool told (`workspace/get`).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::source::{self, Source};

/// Sources looked at, at most.
const MAX_FILES: usize = 20_000;
/// Sources above this size are skipped.
const MAX_BYTES: u64 = 1 << 20;

/// The path of a model path (`file:///…`).
pub fn local(path: &str) -> Option<PathBuf> {
    let rest = path.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    // `file:///C:/x` on Windows.
    if cfg!(windows) && bytes.len() > 2 && bytes[0] == b'/' && bytes[2] == b':' {
        return Some(PathBuf::from(&rest[1..]));
    }
    Some(PathBuf::from(rest))
}

/// The source folders of `model` with the module each is of and its kind, `main` or `test`.
pub fn roots(model: &Value) -> Vec<(String, String, PathBuf)> {
    let mut found = Vec::new();
    for (name, module) in model["modules"].as_object().into_iter().flatten() {
        for content in module["contentRoots"].as_array().into_iter().flatten() {
            for root in content["sourceRoots"].as_array().into_iter().flatten() {
                let kind = root["kind"].as_str().unwrap_or_default();
                let path = root["path"].as_str().and_then(local);
                if let ("main" | "test", Some(path)) = (kind, path) {
                    found.push((name.clone(), kind.to_string(), path));
                }
            }
        }
    }
    found
}

/// Shows `each` the Kotlin sources of `kind` in `model` whose text holds `word`, with the module
/// each is of, until it answers something.
pub fn look<T>(
    model: &Value,
    kind: &str,
    word: &str,
    mut each: impl FnMut(&str, &Path, &Source) -> Option<T>,
) -> Option<T> {
    let mut left = MAX_FILES;
    for (module, _, root) in roots(model).into_iter().filter(|(_, k, _)| k == kind) {
        let mut folders = VecDeque::from([root]);
        while let Some(folder) = folders.pop_front() {
            let Ok(listing) = std::fs::read_dir(&folder) else {
                continue;
            };
            for entry in listing.flatten() {
                let path = entry.path();
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => folders.push_back(path),
                    Ok(_) if path.extension().is_some_and(|e| e == "kt") => {
                        left = left.checked_sub(1)?;
                        if entry.metadata().map_or(u64::MAX, |m| m.len()) > MAX_BYTES {
                            continue;
                        }
                        let found = std::fs::read_to_string(&path)
                            .ok()
                            .filter(|text| text.contains(word))
                            .and_then(|text| source::of(&path, &text))
                            .and_then(|source| each(&module, &path, &source));
                        if found.is_some() {
                            return found;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    None
}

/// The word a source with `class` must hold: the outermost class's name. A file's own class is
/// nowhere in it, but its main function is.
fn word(class: &str) -> &str {
    let simple = class.rsplit('.').next().unwrap_or(class);
    simple.split('$').next().unwrap_or(simple)
}

/// The module whose sources of `kind` declare `class`.
pub fn module_of(model: &Value, kind: &str, class: &str) -> Option<String> {
    let word = if kind == "main" { "main" } else { word(class) };
    look(model, kind, word, |module, _, source| {
        source.declares(class).then(|| module.to_string())
    })
}

/// The classes with a main function, sorted, with the module each is in.
pub fn main_classes(model: &Value) -> Vec<(String, String)> {
    let mut found = Vec::new();
    look(model, "main", "main", |module, _, source| {
        for main in &source.mains {
            found.push((source.full(&main.class), module.to_string()));
        }
        None::<()>
    });
    found.sort();
    found.dedup();
    found
}

/// Where the test `class`, or its function `method`, is written: the file and the line, counted
/// from 0.
pub fn locate(model: &Value, class: &str, method: Option<&str>) -> Option<(PathBuf, usize)> {
    look(model, "test", word(class), |_, path, source| {
        let of = |place: &&source::Place| source.full(&place.class) == class;
        let declared = source.classes.iter().find(of)?;
        let test = source
            .tests
            .iter()
            .filter(of)
            .find(|test| test.function.as_deref() == method);
        Some((path.to_path_buf(), test.unwrap_or(declared).line))
    })
}

#[cfg(test)]
#[path = "project_test.rs"]
mod tests;
