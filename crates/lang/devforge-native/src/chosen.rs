//! Finding the user's programs for settings that name one: what is on the `PATH`, what the user
//! chose (the program itself or a folder it is in), and the answer the settings page shows.
//!
//! A setting with `"x-choices": "file"` (or `"directory"`) and `"x-detect": "<implementation>"`
//! has the plugin asked `detect` (`{key, value, project?}`), answered with [`detected`].

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Where programs are in a folder the user chose: in itself, or where an installation, a virtual
/// environment or a macOS application has them.
const INSIDE: &[&str] = &["", "bin", "Scripts", "Contents/bin"];

/// The files that may be the program `name`.
fn files(name: &str) -> Vec<String> {
    if cfg!(windows) {
        [".exe", ".cmd", ".bat"]
            .iter()
            .map(|ending| format!("{name}{ending}"))
            .collect()
    } else {
        vec![name.to_string()]
    }
}

/// Every program called one of `names` in `folders`, each once.
pub fn within(names: &[&str], folders: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let files: Vec<String> = names.iter().flat_map(|name| files(name)).collect();
    let mut found = Vec::new();
    for folder in folders {
        for file in &files {
            let candidate = folder.join(file);
            if candidate.is_file() && !found.contains(&candidate) {
                found.push(candidate);
            }
        }
    }
    found
}

/// Every program called one of `names` on the `PATH`.
pub fn on_path(names: &[&str]) -> Vec<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    within(names, std::env::split_paths(&path))
}

/// The program at `path`, which the user chose: that file, or the one called one of `names` in
/// that folder.
pub fn chosen(path: &Path, names: &[&str]) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    if !path.is_dir() {
        return None;
    }
    let folders = INSIDE.iter().map(|inside| match *inside {
        "" => path.to_path_buf(),
        inside => path.join(inside),
    });
    within(names, folders).into_iter().next()
}

/// The path the setting asked about in `args` holds, seen from the project; none when it is
/// empty.
pub fn asked(args: &Value) -> Option<PathBuf> {
    let value = args["value"].as_str()?.trim();
    if value.is_empty() {
        return None;
    }
    let project = args["project"].as_str().unwrap_or_default();
    Some(Path::new(project).join(value))
}

/// The answer to `detect`: what was `found`, the one used by itself first, and what the
/// setting's own value `uses`.
pub fn detected(found: &[PathBuf], uses: Option<PathBuf>) -> Value {
    let choices: Vec<Value> = found.iter().map(|path| json!({ "value": path })).collect();
    json!({ "choices": choices, "uses": uses })
}

#[cfg(test)]
#[path = "chosen_test.rs"]
mod tests;
