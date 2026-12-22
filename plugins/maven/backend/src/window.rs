//! The Maven tool window (`ui/maven/index.js`, a UI module of the plugin): what it shows of a
//! project and the choices it keeps for it.
//!
//! The window asks the plugin's code (`pluginBackend/call`, see [`crate::MavenPlugin`]) for
//! [`view`]: the project's modules with their plugins, profiles and dependency tree, from the
//! fast import and, once there is one, the full import's answer. The user's choices for a
//! project ([`Options`]: offline, profiles switched on or off) are kept in the plugin's data
//! folder and go into the full import's request ([`apply`]), so changing one imports again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::full::Settings;

/// The topic the window hears on when a project's view may have changed: `{project}`.
pub const CHANGED: &str = "changed";

/// Maven's default lifecycle phases the window lists, and `clean`.
pub const LIFECYCLE: &[&str] = &[
    "clean", "validate", "compile", "test", "package", "verify", "install", "site", "deploy",
];

/// The user's choices for one project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    /// Resolve from the local repository alone.
    pub offline: bool,
    /// Profiles switched on (`true`) or off (`false`) by the user; the others as Maven decides.
    pub profiles: BTreeMap<String, bool>,
}

impl Options {
    /// The profiles switched, as Maven's `-P` takes them: `id`, or `!id` for one switched off.
    pub fn switches(&self) -> Vec<String> {
        self.profiles
            .iter()
            .map(|(id, on)| if *on { id.clone() } else { format!("!{id}") })
            .collect()
    }

    /// Switches profile `id` on, off, or (`None`) back to Maven's choice.
    pub fn set_profile(&mut self, id: &str, chosen: Option<bool>) {
        match chosen {
            Some(on) => {
                self.profiles.insert(id.to_string(), on);
            }
            None => {
                self.profiles.remove(id);
            }
        }
    }

    /// What the choices add to the full import's fingerprint.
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
        Error::new("maven.io")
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

/// The user's settings with their choices for the project on top.
pub fn apply(settings: &Settings, options: &Options) -> Settings {
    let mut applied = settings.clone();
    applied.offline |= options.offline;
    for (id, on) in &options.profiles {
        applied.active_profiles.retain(|p| p != id);
        applied.inactive_profiles.retain(|p| p != id);
        if *on {
            applied.active_profiles.push(id.clone());
        } else {
            applied.inactive_profiles.push(id.clone());
        }
    }
    applied
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// Every profile of the answer's modules once, in the order first met: `{id, active, chosen}`,
/// `active` if Maven used it in any module, `chosen` the user's choice or null.
fn profiles(answer: Option<&Value>, options: &Options) -> Vec<Value> {
    let mut found: Vec<(String, bool)> = Vec::new();
    let modules = answer
        .and_then(|a| a["modules"].as_array())
        .into_iter()
        .flatten();
    for profile in modules.flat_map(|m| m["profiles"].as_array().into_iter().flatten()) {
        let id = text(profile, "id");
        if id.is_empty() {
            continue;
        }
        let active = profile["active"].as_bool().unwrap_or(false);
        match found.iter_mut().find(|(known, _)| known == id) {
            Some((_, seen)) => *seen |= active,
            None => found.push((id.to_string(), active)),
        }
    }
    // A choice for a profile no module declares any more still shows, so it can be undone.
    for id in options.profiles.keys() {
        if !found.iter().any(|(known, _)| known == id) {
            found.push((id.clone(), false));
        }
    }
    found
        .into_iter()
        .map(|(id, active)| {
            let chosen = options.profiles.get(&id).copied();
            json!({ "id": id, "active": active, "chosen": chosen })
        })
        .collect()
}

/// A dependency as the window shows it: `group:artifact[:classifier]`, its version, scope and
/// whether it is optional, with its own dependencies.
fn dependency(node: &Value) -> Value {
    let mut name = format!("{}:{}", text(node, "groupId"), text(node, "artifactId"));
    let classifier = text(node, "classifier");
    if !classifier.is_empty() {
        name.push(':');
        name.push_str(classifier);
    }
    let children: Vec<Value> = node["children"]
        .as_array()
        .into_iter()
        .flatten()
        .map(dependency)
        .collect();
    json!({
        "name": name,
        "version": text(node, "version"),
        "scope": text(node, "scope"),
        "optional": node["optional"].as_bool().unwrap_or(false),
        "omitted": node["omitted"].as_str(),
        "managedFrom": node["managedFrom"].as_str(),
        "children": children,
    })
}

/// A build plugin as the window shows it, with the goals its executions run.
fn plugin(entry: &Value) -> Value {
    let goals: Vec<&str> = entry["goals"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    json!({
        "name": format!("{}:{}", text(entry, "groupId"), text(entry, "artifactId")),
        "prefix": prefix(text(entry, "artifactId")),
        "version": text(entry, "version"),
        "goals": goals,
    })
}

/// The prefix Maven knows a plugin by: `maven-compiler-plugin` → `compiler`,
/// `spring-boot-maven-plugin` → `spring-boot`; the artifact id otherwise.
pub fn prefix(artifact: &str) -> String {
    if let Some(middle) = artifact
        .strip_prefix("maven-")
        .and_then(|rest| rest.strip_suffix("-plugin"))
    {
        return middle.to_string();
    }
    artifact
        .strip_suffix("-maven-plugin")
        .unwrap_or(artifact)
        .to_string()
}

/// What the window shows of the project at `root`: its modules from the fast import's `model`,
/// each with what the full import's `answer` says of it; the profiles; the user's choices.
pub fn view(
    root: &Path,
    model: &Value,
    answer: Option<&Value>,
    options: &Options,
    importing: bool,
) -> Value {
    let resolved: BTreeMap<&str, &Value> = answer
        .and_then(|a| a["modules"].as_array())
        .into_iter()
        .flatten()
        .map(|m| (text(m, "pom"), m))
        .collect();
    let modules: Vec<Value> = model["modules"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|module| {
            let maven = &module["properties"]["maven"];
            let pom = text(maven, "pom");
            let full = resolved.get(pom).copied();
            let list = |key: &str, each: fn(&Value) -> Value| -> Value {
                full.and_then(|m| m[key].as_array())
                    .map(|items| Value::Array(items.iter().map(each).collect()))
                    .unwrap_or(Value::Null)
            };
            json!({
                "name": text(module, "name"),
                "displayName": maven["name"].as_str().unwrap_or_else(|| text(module, "name")),
                "groupId": text(maven, "groupId"),
                "artifactId": text(maven, "artifactId"),
                "version": text(maven, "version"),
                "packaging": text(maven, "packaging"),
                "pom": pom,
                "plugins": list("plugins", plugin),
                "dependencies": list("tree", dependency),
                "problems": full
                    .and_then(|m| m["problems"].as_array())
                    .map_or(0, Vec::len),
            })
        })
        .collect();
    json!({
        "project": root.display().to_string(),
        "modules": modules,
        "lifecycle": LIFECYCLE,
        "profiles": profiles(answer, options),
        "offline": options.offline,
        "resolved": answer.is_some(),
        "importing": importing,
    })
}

#[cfg(test)]
#[path = "window_test.rs"]
mod tests;
