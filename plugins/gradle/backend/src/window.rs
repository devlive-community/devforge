//! The Gradle tool window (`ui/gradle/index.js`, a UI module of the plugin): what it shows of a
//! project and the choices it keeps for it.
//!
//! The window asks the plugin's code (`pluginBackend/call`, see [`crate::GradlePlugin`]) for
//! [`view`]: the project's Gradle builds, each with its Gradle projects as Gradle answered for
//! them (their tasks by group, and their dependencies). The user's choices for a project
//! ([`Options`]: offline) are kept in the plugin's data folder and go into the import's request
//! and the tasks the window runs, so changing one imports again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The topic the window hears on when a project's view may have changed: `{project}`.
pub const CHANGED: &str = "changed";

/// The user's choices for one project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    /// Resolve from Gradle's caches alone (`--offline`).
    pub offline: bool,
}

impl Options {
    /// What the choices add to the import's fingerprint.
    pub fn fingerprint(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// Where the choices for the project at `root` are kept in the plugin's data folder.
pub fn options_file(data: &Path, root: &Path) -> PathBuf {
    data.join("options")
        .join(format!("{}.json", crate::full::key(root)))
}

/// The choices kept for `root`; none if there are none or they cannot be read.
pub fn load_options(data: &Path, root: &Path) -> Options {
    let Ok(text) = std::fs::read_to_string(options_file(data, root)) else {
        return Options::default();
    };
    let kept: Value = serde_json::from_str(&text).unwrap_or_default();
    if kept["root"] != root.display().to_string() {
        return Options::default();
    }
    serde_json::from_value(kept["options"].clone()).unwrap_or_default()
}

/// Keeps `options` for `root`.
pub fn save_options(data: &Path, root: &Path, options: &Options) -> Result<()> {
    let file = options_file(data, root);
    let io = |e: std::io::Error| {
        Error::new("gradle.io")
            .with("path", file.display().to_string())
            .with("reason", e.to_string())
    };
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let kept = json!({ "root": root.display().to_string(), "options": options });
    let partial = file.with_extension("part");
    std::fs::write(&partial, kept.to_string()).map_err(io)?;
    std::fs::rename(&partial, &file).map_err(io)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// The group the window lists tasks without one under.
pub const OTHER: &str = "other";

/// A Gradle project's tasks by group (`{group, tasks: [{name, path, description}]}`), the
/// groups by name with [`OTHER`] last, the tasks by name.
pub fn task_groups(tasks: &[Value]) -> Vec<Value> {
    let mut groups: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    for task in tasks {
        if text(task, "name").is_empty() {
            continue;
        }
        let group = text(task, "group").trim().to_lowercase();
        let group = if group.is_empty() {
            OTHER.to_string()
        } else {
            group
        };
        groups.entry(group).or_default().push(task);
    }
    let other = groups.remove(OTHER);
    groups
        .into_iter()
        .chain(other.map(|tasks| (OTHER.to_string(), tasks)))
        .map(|(group, mut tasks)| {
            tasks.sort_by(|a, b| text(a, "name").cmp(text(b, "name")));
            let tasks: Vec<Value> = tasks
                .into_iter()
                .map(|task| {
                    json!({
                        "name": text(task, "name"),
                        "path": text(task, "path"),
                        "description": task["description"].as_str(),
                    })
                })
                .collect();
            json!({ "group": group, "tasks": tasks })
        })
        .collect()
}

/// A Gradle project's dependencies as the window lists them: other projects first, then the
/// libraries (`group:artifact`, version), each once with its widest scope as Gradle said it.
fn dependencies(module: &Value) -> Vec<Value> {
    let mut projects: Vec<Value> = Vec::new();
    let mut libraries: BTreeMap<String, (String, String)> = BTreeMap::new();
    for dependency in module["dependencies"].as_array().into_iter().flatten() {
        let scope = text(dependency, "scope").to_lowercase();
        match text(dependency, "kind") {
            "module" => {
                let name = text(dependency, "name");
                if !projects.iter().any(|known| known["name"] == name) {
                    projects.push(json!({ "kind": "project", "name": name, "scope": scope }));
                }
            }
            "library" => {
                let (name, version) = if text(dependency, "artifact").is_empty() {
                    let file = Path::new(text(dependency, "file"));
                    let name = file
                        .file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                    (name, String::new())
                } else {
                    (
                        format!(
                            "{}:{}",
                            text(dependency, "group"),
                            text(dependency, "artifact")
                        ),
                        text(dependency, "version").to_string(),
                    )
                };
                if name.is_empty() {
                    continue;
                }
                libraries
                    .entry(name)
                    .and_modify(|(_, known)| *known = wider(known, &scope))
                    .or_insert((version, scope));
            }
            _ => {}
        }
    }
    projects
        .into_iter()
        .chain(libraries.into_iter().map(|(name, (version, scope))| {
            json!({ "kind": "library", "name": name, "version": version, "scope": scope })
        }))
        .collect()
}

/// The wider of two of Gradle's IDE scopes; `provided` and `runtime` together are `compile`.
fn wider(a: &str, b: &str) -> String {
    let rank = |scope: &str| match scope {
        "compile" => 3,
        "provided" | "runtime" => 2,
        _ => 1,
    };
    if a == b {
        return a.to_string();
    }
    if (a == "provided" && b == "runtime") || (a == "runtime" && b == "provided") {
        return "compile".to_string();
    }
    if rank(a) >= rank(b) { a } else { b }.to_string()
}

/// A build as the window shows it: its folder and name, and its Gradle projects from
/// `answer` (none before Gradle answered: `resolved` is false).
pub fn build(root: &Path, answer: Option<&Value>) -> Value {
    let name = root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let mut modules: Vec<Value> = answer
        .and_then(|a| a["modules"].as_array())
        .into_iter()
        .flatten()
        .map(|module| {
            let tasks = module["tasks"]
                .as_array()
                .map(|tasks| Value::Array(task_groups(tasks)))
                .unwrap_or(Value::Null);
            json!({
                "name": text(module, "name"),
                "path": text(module, "path"),
                "dir": text(module, "dir"),
                "tasks": tasks,
                "dependencies": dependencies(module),
            })
        })
        .collect();
    // The root project first, then the others by their Gradle path.
    modules.sort_by(|a, b| {
        let key = |m: &Value| (text(m, "path") != ":", text(m, "path").to_string());
        key(a).cmp(&key(b))
    });
    json!({
        "root": root.display().to_string(),
        "name": name,
        "gradleVersion": answer.and_then(|a| a["gradleVersion"].as_str()),
        "resolved": answer.is_some(),
        "modules": modules,
    })
}

/// What the window shows of the project at `root`: its builds (folder and Gradle's last
/// answer for it), the user's choices, whether an import runs.
pub fn view(
    root: &Path,
    builds: &[(PathBuf, Option<Value>)],
    options: &Options,
    importing: bool,
) -> Value {
    let builds: Vec<Value> = builds
        .iter()
        .map(|(folder, answer)| build(folder, answer.as_ref()))
        .collect();
    json!({
        "project": root.display().to_string(),
        "builds": builds,
        "offline": options.offline,
        "importing": importing,
    })
}

#[cfg(test)]
#[path = "window_test.rs"]
mod tests;
