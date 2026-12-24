//! Running a project's JavaScript: the scripts of its `package.json` files with the package
//! manager the project uses, and single files with Node.js.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// The endings of the files Node.js runs; types are left out as it reads the file.
const RUNNABLE: &[&str] = &["js", "mjs", "cjs", "ts", "mts", "cts"];

/// The file each package manager keeps the versions it installed in.
const LOCKS: &[(&str, &str)] = &[
    ("pnpm-lock.yaml", "pnpm"),
    ("yarn.lock", "yarn"),
    ("bun.lock", "bun"),
    ("bun.lockb", "bun"),
    ("package-lock.json", "npm"),
    ("npm-shrinkwrap.json", "npm"),
];

const MANAGERS: &[&str] = &["npm", "pnpm", "yarn", "bun"];

/// The options of a configuration that runs a script.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScriptOptions {
    pub script: String,
    pub folder: String,
    pub package_manager: String,
    pub arguments: Vec<String>,
    pub environment: Vec<String>,
}

/// The options of a configuration that runs a file.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NodeOptions {
    pub file: String,
    pub arguments: Vec<String>,
    pub node_options: Vec<String>,
    pub working_directory: String,
    pub environment: Vec<String>,
}

/// Finds a program by its name.
pub type Find<'a> = dyn Fn(&str) -> Option<PathBuf> + 'a;

/// The program `name` on the `PATH`.
pub fn on_path(name: &str) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd"]
    } else {
        &[""]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| endings.iter().map(move |e| dir.join(format!("{name}{e}"))))
        .find(|candidate| candidate.is_file())
}

pub(crate) fn found(find: &Find<'_>, name: &str) -> Result<PathBuf> {
    find(name).ok_or_else(|| Error::new("javascript.program-missing").with("program", name))
}

pub(crate) fn environment(entries: &[String]) -> Result<Map<String, Value>> {
    let mut env = Map::new();
    for entry in entries.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        match entry.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => return Err(Error::new("javascript.environment-invalid").with("entry", entry)),
        }
    }
    Ok(env)
}

fn read_package(folder: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(folder.join("package.json")).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// The package manager of the package in `folder`: the one its `package.json`, or one above it
/// up to `project`, names, or whose lock file is nearest; else npm.
pub fn manager(project: &Path, folder: &Path) -> &'static str {
    for dir in folder
        .ancestors()
        .take_while(|dir| dir.starts_with(project))
    {
        let named = read_package(dir).and_then(|package| {
            let named = package["packageManager"].as_str()?;
            let name = named.split('@').next()?;
            MANAGERS.iter().find(|m| **m == name).copied()
        });
        let locked = || {
            LOCKS
                .iter()
                .find(|(file, _)| dir.join(file).is_file())
                .map(|(_, manager)| *manager)
        };
        if let Some(manager) = named.or_else(locked) {
            return manager;
        }
    }
    "npm"
}

/// How to run a script.
pub fn script(project: &Path, options: &ScriptOptions, find: &Find<'_>) -> Result<Value> {
    let folder = project.join(options.folder.trim());
    let package = read_package(&folder).ok_or_else(|| {
        Error::new("javascript.package-missing").with("folder", folder.display().to_string())
    })?;
    let name = options.script.trim();
    if !package["scripts"][name].is_string() {
        return Err(Error::new("javascript.script-missing").with("script", name));
    }
    let manager = MANAGERS
        .iter()
        .find(|m| **m == options.package_manager)
        .copied()
        .unwrap_or_else(|| manager(project, &folder));
    let mut args = vec!["run".to_string(), name.to_string()];
    if manager == "npm" && !options.arguments.is_empty() {
        // npm takes what comes before this for itself.
        args.push("--".into());
    }
    args.extend(options.arguments.iter().cloned());
    Ok(json!({
        "command": found(find, manager)?,
        "args": args,
        "env": environment(&options.environment)?,
        "cwd": folder,
    }))
}

/// How to run a file with Node.js.
pub fn node(project: &Path, options: &NodeOptions, find: &Find<'_>) -> Result<Value> {
    let mut args = options.node_options.clone();
    args.push(project.join(options.file.trim()).display().to_string());
    args.extend(options.arguments.iter().cloned());
    Ok(json!({
        "command": found(find, "node")?,
        "args": args,
        "env": environment(&options.environment)?,
        "cwd": project.join(options.working_directory.trim()),
    }))
}

/// A script a `package.json` declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub name: String,
    /// The line its name is on, counted from 0.
    pub line: usize,
}

/// The scripts of the `package.json` whose text is `text`, which may be half written.
pub fn scripts(text: &str) -> Vec<Script> {
    let mut found = Vec::new();
    let mut line = 0;
    // The key each open object or array belongs to.
    let mut open: Vec<Option<String>> = Vec::new();
    // The string read last, and the key whose value comes next.
    let mut last: Option<(String, usize)> = None;
    let mut key: Option<String> = None;
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '\n' => line += 1,
            '"' => {
                let mut end = text.len();
                let mut escaped = false;
                for (i, c) in chars.by_ref() {
                    match c {
                        _ if escaped => escaped = false,
                        '\\' => escaped = true,
                        // A string that is not closed ends with its line.
                        '"' | '\n' => {
                            end = i + 1;
                            break;
                        }
                        _ => {}
                    }
                }
                let raw = &text[at..end];
                last = serde_json::from_str(raw).ok().map(|s| (s, line));
                line += usize::from(raw.ends_with('\n'));
            }
            ':' => {
                if let Some((name, line)) = last.take() {
                    if open.len() == 2 && open[1].as_deref() == Some("scripts") {
                        found.push(Script {
                            name: name.clone(),
                            line,
                        });
                    }
                    key = Some(name);
                }
            }
            '{' | '[' => open.push(key.take()),
            '}' | ']' => {
                open.pop();
            }
            ',' => key = None,
            _ => {}
        }
    }
    found
}

pub(crate) fn relative(project: &Path, path: &Path) -> Option<String> {
    let inner = path.strip_prefix(project).ok()?;
    let parts: Vec<String> = inner
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(parts.join("/"))
}

/// What a script's configuration is called: a package in a folder of the project says which.
fn title(script: &str, folder: &str) -> String {
    match folder.rsplit('/').next().filter(|last| !last.is_empty()) {
        Some(last) => format!("{script} ({last})"),
        None => script.to_string(),
    }
}

/// The lines of the `package.json` at `path` that run a script.
pub fn places(project: &Path, path: &Path, text: &str) -> Vec<Value> {
    let Some(folder) = package_folder(project, path) else {
        return Vec::new();
    };
    scripts(text)
        .iter()
        .map(|s| json!({ "line": s.line, "name": title(&s.name, &folder) }))
        .collect()
}

/// The folder of the `package.json` at `path`, from the project's; none for other files.
fn package_folder(project: &Path, path: &Path) -> Option<String> {
    (path.file_name()? == "package.json")
        .then(|| relative(project, path.parent()?))
        .flatten()
}

/// A configuration running the script on `line` of the `package.json` at `path`.
pub fn produce_script(project: &Path, path: &Path, text: &str, line: usize) -> Option<Value> {
    let folder = package_folder(project, path)?;
    let script = scripts(text).into_iter().find(|s| s.line == line)?;
    let mut options = json!({ "script": script.name });
    if !folder.is_empty() {
        options["folder"] = json!(folder);
    }
    Some(json!({ "name": title(&script.name, &folder), "options": options }))
}

/// A configuration running the file at `path` with Node.js.
pub fn produce_node(project: &Path, path: &Path) -> Option<Value> {
    let name = path.file_name()?.to_str()?;
    let (stem, ending) = name.rsplit_once('.')?;
    // Declarations have nothing to run.
    if !RUNNABLE.contains(&ending) || stem.ends_with(".d") {
        return None;
    }
    Some(json!({ "name": name, "options": { "file": relative(project, path)? } }))
}

/// The scripts of the project's own `package.json`, to choose from.
pub fn choices(project: &Path) -> Vec<Value> {
    let Some(package) = read_package(project) else {
        return Vec::new();
    };
    package["scripts"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, runs)| json!({ "value": name, "label": name, "detail": runs }))
        .collect()
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
