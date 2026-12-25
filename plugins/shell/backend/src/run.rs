//! Running a script: with the program its first line names, or the shell its name stands for.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::words;

/// Finds a program on the search path.
pub type Find<'a> = dyn Fn(&str) -> Option<PathBuf> + 'a;

pub fn on_path(name: &str) -> Option<PathBuf> {
    // `bash.exe` in the system's folder runs scripts in Linux, which sees other paths.
    #[cfg(windows)]
    if matches!(name, "bash" | "sh")
        && let Some(root) = std::env::var_os("ProgramFiles")
    {
        let git = Path::new(&root).join(format!("Git/bin/{name}.exe"));
        if git.is_file() {
            return Some(git);
        }
    }
    let path = devforge_base::programs::search_path()
        .map(std::ffi::OsStr::to_os_string)
        .or_else(|| std::env::var_os("PATH"))?;
    let ending = if cfg!(windows) { ".exe" } else { "" };
    std::env::split_paths(&path)
        .map(|folder| folder.join(format!("{name}{ending}")))
        .find(|candidate| candidate.is_file())
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    pub file: String,
    pub arguments: Vec<String>,
    /// The program that runs it, instead of the one the script asks for.
    pub shell: String,
    pub working_directory: String,
    pub environment: Vec<String>,
}

fn environment(entries: &[String]) -> Result<Map<String, Value>> {
    let mut env = Map::new();
    for entry in entries.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        match entry.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => return Err(Error::new("shell.environment-invalid").with("entry", entry)),
        }
    }
    Ok(env)
}

/// How to run a script.
pub fn launch(project: &Path, options: &Options, find: &Find<'_>) -> Result<Value> {
    let file = project.join(options.file.trim());
    let text = std::fs::read(&file)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .map_err(|_| Error::new("shell.file-missing").with("file", file.display().to_string()))?;
    let chosen = options.shell.trim();
    let mut words: Vec<&str> = match words::shebang(&text) {
        _ if !chosen.is_empty() => vec![chosen],
        Some(words) => words,
        None if words::is_zsh(&file, &text) => vec!["zsh"],
        None => vec!["bash"],
    };
    let named = words.remove(0);
    let program = Path::new(named);
    let program = if program.is_absolute() && program.is_file() {
        program.to_path_buf()
    } else {
        // `/bin/bash` where it is somewhere else.
        let name = named.rsplit('/').next().unwrap_or(named);
        find(name).ok_or_else(|| Error::new("shell.program-missing").with("program", name))?
    };
    let mut args: Vec<String> = words.iter().map(|word| (*word).to_string()).collect();
    args.push(file.display().to_string());
    args.extend(options.arguments.iter().cloned());
    Ok(json!({
        "command": program,
        "args": args,
        "env": environment(&options.environment)?,
        "cwd": project.join(options.working_directory.trim()),
    }))
}

/// A configuration running the script at `path`.
pub fn produce(project: &Path, path: &Path) -> Option<Value> {
    let name = path.file_name()?.to_str()?;
    let runs = [".sh", ".bash", ".zsh", ".ksh"]
        .iter()
        .any(|ending| name.ends_with(ending));
    if !runs {
        return None;
    }
    let parts: Vec<String> = path
        .strip_prefix(project)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(json!({ "name": name, "options": { "file": parts.join("/") } }))
}

/// The line that runs a script: its first, when that names the program for it.
pub fn places(path: &Path, text: &str) -> Vec<Value> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    words::shebang(text)
        .map(|_| json!({ "line": 0, "name": name }))
        .into_iter()
        .collect()
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
