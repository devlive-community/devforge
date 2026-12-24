//! Execution targets: where else than on this computer a run configuration can run, such as in a
//! container or on another computer.
//!
//! A type of target says what one of it is described by (a JSON Schema object, from which the
//! page draws its form). Plugins declare types through [`EXECUTION_TARGET_POINT`]:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.executionTarget"]]
//! id = "box"
//! title = "target.box.title"         # keys of the plugin's messages
//! description = "target.box.description"
//! impl = "box"                       # asked `launch` and `check` (see below)
//! platforms = ["windows"]            # only there; everywhere when left out
//! schema = { type = "object", properties = { host = { type = "string", title = "target.box.host" } } }
//! ```
//!
//! What runs is worked out, and built, as for this computer. Then the target's code is asked
//! `launch` with `{project, target: {name, type, options}, launch: {command, args, env, cwd},
//! debug?}`, `debug` being the port of this computer the debugger will connect to, and answers
//! `{launch, cleanup?}`: `launch` a program of this computer that runs the given one there,
//! passing on its input, output and exit code, and `cleanup` one that is run, unseen, once it has
//! ended or was ended, to end what may still run there. Asked `check` with `{project, target}` it
//! answers `{about}`, a line on what it found there, or fails.
//!
//! A project keeps its targets in [`FILE`], and a run configuration names the one it runs on
//! (`target`):
//!
//! ```toml
//! [[target]]
//! name = "Box"
//! type = "com.example.sample/box"
//!
//! [target.options]
//! host = "box.local"
//! ```

use std::path::{Path, PathBuf};

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::Manifest;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The platform's extension point for types of execution targets.
pub const EXECUTION_TARGET_POINT: &str = "org.devlive.devforge.platform.executionTarget";
/// Where a project keeps its targets.
pub const FILE: &str = ".devforge/targets.toml";
/// The method a type's code is asked to describe a target.
pub const CHECK: &str = "check";

/// A type of execution targets.
#[derive(Debug, Clone, PartialEq)]
pub struct TargetType {
    pub plugin: PluginId,
    /// Unique: `<plugin>/<id>`.
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub schema: Value,
    pub implementation: String,
}

impl TargetType {
    pub fn info(&self) -> Value {
        json!({
            "id": self.id,
            "plugin": self.plugin,
            "title": self.title,
            "description": self.description,
            "schema": self.schema,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TypePayload {
    id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    schema: Value,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    platforms: Vec<String>,
}

/// The type a plugin's contribution `payload` declares, unless it is for other systems.
pub fn target_type(manifest: &Manifest, payload: &Value) -> Result<Option<TargetType>> {
    let plugin = manifest.id();
    let invalid = |reason: String| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", EXECUTION_TARGET_POINT)
            .with("reason", reason)
    };
    let parsed: TypePayload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(e.to_string()))?;
    if parsed.id.is_empty() || parsed.id.contains('/') {
        return Err(invalid("id must be a plain name".into()));
    }
    if parsed.schema.get("type") != Some(&json!("object")) {
        return Err(invalid("schema must be an object schema".into()));
    }
    let here = parsed.platforms.is_empty()
        || parsed
            .platforms
            .iter()
            .any(|name| name == std::env::consts::OS);
    Ok(here.then(|| TargetType {
        plugin: plugin.clone(),
        id: format!("{plugin}/{}", parsed.id),
        title: parsed.title,
        description: parsed.description,
        schema: parsed.schema,
        implementation: parsed.implementation,
    }))
}

/// A target as stored and as the page sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default = "no_options")]
    pub options: Value,
}

fn no_options() -> Value {
    json!({})
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default, rename = "target")]
    targets: Vec<Target>,
}

fn file(root: &Path) -> PathBuf {
    root.join(FILE)
}

fn failed(path: &Path, reason: &dyn std::fmt::Display) -> Error {
    Error::new("run.target.file")
        .with("path", path.display().to_string())
        .with("reason", reason.to_string())
}

/// The targets of the project at `root`, by name.
pub fn list(root: &Path) -> Result<Vec<Target>> {
    let path = file(root);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(failed(&path, &e)),
    };
    let stored: Stored = toml::from_str(&text).map_err(|e| failed(&path, &e.message()))?;
    let mut targets = stored.targets;
    targets.sort_by_key(|target| target.name.to_lowercase());
    Ok(targets)
}

/// The target of the project at `root` called `name`.
pub fn find(root: &Path, name: &str) -> Result<Target> {
    list(root)?
        .into_iter()
        .find(|target| target.name == name)
        .ok_or_else(|| Error::new("run.target.unknown").with("name", name))
}

fn write(root: &Path, targets: Vec<Target>) -> Result<()> {
    let path = file(root);
    let text = toml::to_string_pretty(&Stored { targets }).map_err(|e| failed(&path, &e))?;
    let partial = path.with_extension("toml.part");
    std::fs::create_dir_all(path.parent().unwrap_or(root))
        .and_then(|()| std::fs::write(&partial, text))
        .and_then(|()| std::fs::rename(&partial, &path))
        .map_err(|e| failed(&path, &e))
}

/// Stores `target` for the project at `root`, in place of the one called `previous`, if any.
pub fn save(root: &Path, target: &Target, previous: Option<&str>) -> Result<()> {
    if target.name.trim().is_empty() {
        return Err(Error::new("run.target.no-name"));
    }
    let mut targets = list(root)?;
    targets.retain(|one| Some(one.name.as_str()) != previous);
    if targets.iter().any(|one| one.name == target.name) {
        return Err(Error::new("run.target.exists").with("name", target.name.clone()));
    }
    targets.push(target.clone());
    write(root, targets)
}

/// Removes the target of the project at `root` called `name`.
pub fn delete(root: &Path, name: &str) -> Result<()> {
    find(root, name)?;
    let mut targets = list(root)?;
    targets.retain(|one| one.name != name);
    write(root, targets)
}

#[cfg(test)]
#[path = "execution_targets_test.rs"]
mod tests;
