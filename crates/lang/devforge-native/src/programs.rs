//! Finding the user's programs: one chosen in the settings, else on the `PATH`, else where
//! installers put it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::chosen::chosen as at;
use devforge_base::{Error, Result};
use serde_json::{Map, Value, json};

/// Reads a variable of the environment.
pub type Variable<'a> = dyn Fn(&str) -> Option<String> + 'a;

pub fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// The user's home folder.
pub fn home(variable: &Variable<'_>) -> Option<PathBuf> {
    variable(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn search_path(variable: &Variable<'_>) -> Vec<PathBuf> {
    let path = variable("PATH").unwrap_or_default();
    std::env::split_paths(&path).collect()
}

/// Every `name` on the `PATH` and then in `folders`.
pub fn all(name: &str, folders: &[PathBuf], variable: &Variable<'_>) -> Vec<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let mut found = Vec::new();
    for folder in search_path(variable).iter().chain(folders) {
        let candidate = folder.join(&file);
        if candidate.is_file() && !found.contains(&candidate) {
            found.push(candidate);
        }
    }
    found
}

/// The program `name` the user chose in the settings, itself or a folder it is in; none when
/// `chosen` is empty.
pub fn own(name: &str, chosen: &str) -> Result<Option<PathBuf>> {
    let chosen = chosen.trim();
    if chosen.is_empty() {
        return Ok(None);
    }
    match at(Path::new(chosen), &[name]) {
        Some(program) => Ok(Some(program)),
        None => Err(Error::new("native.program-not-found").with("path", chosen)),
    }
}

/// `name`: as `chosen` in the settings, on the `PATH`, or in one of `folders`.
pub fn find(
    name: &str,
    chosen: &str,
    folders: &[PathBuf],
    variable: &Variable<'_>,
) -> Result<Option<PathBuf>> {
    Ok(own(name, chosen)?.or_else(|| all(name, folders, variable).into_iter().next()))
}

/// Where installers put the programs of LLVM.
pub fn llvm_folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = if cfg!(windows) {
        vec!["C:\\Program Files\\LLVM\\bin".into()]
    } else {
        vec![
            "/opt/homebrew/opt/llvm/bin".into(),
            "/usr/local/opt/llvm/bin".into(),
        ]
    };
    // Debian keeps the versions beside each other; the newest is wanted.
    let versions = std::fs::read_dir("/usr/lib")
        .into_iter()
        .flatten()
        .flatten();
    let mut versions: Vec<(u32, PathBuf)> = versions
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let version = name.strip_prefix("llvm-")?.parse().ok()?;
            Some((version, entry.path().join("bin")))
        })
        .collect();
    versions.sort_by_key(|(version, _)| std::cmp::Reverse(*version));
    folders.extend(versions.into_iter().map(|(_, folder)| folder));
    folders
}

/// The program `name` of Xcode or its command line tools. Without those, macOS would offer to
/// install them when it is asked for one.
pub fn of_xcode(name: &str) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let asked = |program: &str, args: &[&str]| {
        let output = Command::new(program)
            .args(args)
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        output.status.success().then_some(PathBuf::from(text))
    };
    asked("/usr/bin/xcode-select", &["-p"]).filter(|folder| folder.is_dir())?;
    asked("/usr/bin/xcrun", &["-f", name]).filter(|path| path.is_file())
}

/// The `PATH` for what itself starts `program` by its name: with its folder at the start; none
/// when it is there already.
pub fn path_with(program: &Path, variable: &Variable<'_>) -> Option<String> {
    let folder = program.parent()?.to_path_buf();
    let mut folders = search_path(variable);
    if folders.first() == Some(&folder) {
        return None;
    }
    folders.insert(0, folder);
    let joined = std::env::join_paths(folders).ok()?;
    Some(joined.to_string_lossy().into_owned())
}

/// The variables a configuration sets, `NAME=value` each, and the `PATH` if one is given.
pub fn variables(entries: &[String], path: Option<&str>) -> Result<Map<String, Value>> {
    let mut env = Map::new();
    if let Some(path) = path {
        env.insert("PATH".into(), json!(path));
    }
    for entry in entries.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        match entry.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => return Err(Error::new("native.environment-invalid").with("entry", entry)),
        }
    }
    Ok(env)
}

#[cfg(test)]
#[path = "programs_test.rs"]
mod tests;
