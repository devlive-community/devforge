//! How a target or a recipe is run, and which lines of a file run one.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{Entry, Kind};

/// Finds a program on the search path.
pub type Find<'a> = dyn Fn(&str) -> Option<PathBuf> + 'a;

pub fn on_path(name: &str) -> Option<PathBuf> {
    let path = devforge_base::programs::search_path()
        .map(std::ffi::OsStr::to_os_string)
        .or_else(|| std::env::var_os("PATH"))?;
    let ending = if cfg!(windows) { ".exe" } else { "" };
    std::env::split_paths(&path)
        .map(|folder| folder.join(format!("{name}{ending}")))
        .find(|candidate| candidate.is_file())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Options {
    pub file: String,
    pub target: String,
    pub arguments: Vec<String>,
    pub environment: Vec<String>,
}

fn environment(entries: &[String]) -> Result<Map<String, Value>> {
    let mut env = Map::new();
    for entry in entries.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        match entry.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => return Err(Error::new("scripts.environment-invalid").with("entry", entry)),
        }
    }
    Ok(env)
}

/// How to run what `options` name, in the folder of its file.
pub fn launch(kind: Kind, project: &Path, options: &Options, find: &Find<'_>) -> Result<Value> {
    let file = project.join(options.file.trim());
    let missing = || Error::new("scripts.file-missing").with("file", file.display().to_string());
    if !file.is_file() {
        return Err(missing());
    }
    let (folder, name) = file.parent().zip(file.file_name()).ok_or_else(missing)?;
    let (programs, flag): (&[&str], &str) = match kind {
        Kind::Just => (&["just"], "--justfile"),
        // What MSYS2 and MinGW call it on Windows, and what BSDs do.
        _ => (&["make", "gmake", "mingw32-make"], "-f"),
    };
    let program = programs.iter().find_map(|program| find(program));
    let program = program
        .ok_or_else(|| Error::new("scripts.program-missing").with("program", programs[0]))?;
    let mut args = vec![flag.to_string(), name.to_string_lossy().into_owned()];
    let target = Some(options.target.trim()).filter(|target| !target.is_empty());
    args.extend(target.map(Into::into));
    args.extend(options.arguments.iter().cloned());
    Ok(json!({
        "command": program,
        "args": args,
        "env": environment(&options.environment)?,
        "cwd": folder,
    }))
}

/// `path` as the project's configurations name it.
pub fn relative(project: &Path, path: &Path) -> Option<String> {
    let inner = path.strip_prefix(project).ok()?;
    let parts = inner.components();
    let parts: Vec<_> = parts.map(|c| c.as_os_str().to_string_lossy()).collect();
    Some(parts.join("/"))
}

/// What the configuration of `entry` is called: one in a folder of the project says which.
pub fn title(kind: Kind, entry: &Entry, file: &str) -> String {
    let program = if kind == Kind::Just { "just" } else { "make" };
    let folder = file.rsplit('/').nth(1);
    let folder = folder.map(|folder| format!(" ({folder})"));
    format!("{program} {}{}", entry.name, folder.unwrap_or_default())
}

/// A configuration running `entry` of the file at `path`.
pub fn configuration(kind: Kind, project: &Path, path: &Path, entry: &Entry) -> Option<Value> {
    let file = relative(project, path)?;
    Some(json!({
        "name": title(kind, entry, &file),
        "options": { "file": file, "target": entry.name },
    }))
}

/// The configuration of what is at `line`.
pub fn produce(kind: Kind, project: &Path, path: &Path, text: &str, line: usize) -> Option<Value> {
    if Kind::of(path)? != kind {
        return None;
    }
    let entries = kind.entries(text);
    let entry = entries.iter().find(|entry| entry.line == line)?;
    configuration(kind, project, path, entry)
}

/// The lines that run something; one for a rule of several targets, which runs the first.
pub fn places(kind: Kind, project: &Path, path: &Path, text: &str) -> Vec<Value> {
    if Kind::of(path) != Some(kind) {
        return Vec::new();
    }
    let file = relative(project, path).unwrap_or_default();
    let mut entries = kind.entries(text);
    entries.dedup_by_key(|entry| entry.line);
    // One that needs arguments fails without.
    let runs = |entry: &&Entry| !entry.parameters.iter().any(|p| p.required);
    entries
        .iter()
        .filter(runs)
        .map(|entry| json!({ "line": entry.line, "name": title(kind, entry, &file) }))
        .collect()
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
