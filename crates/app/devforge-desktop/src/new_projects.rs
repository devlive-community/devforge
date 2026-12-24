//! New projects: plugins that make a project (from a template, or a service generating one) in
//! a new folder, which then opens. The welcome window lists them and draws each one's form from
//! its schema, as run configuration forms are drawn.
//!
//! A plugin offers one by contributing to [`PROJECT_GENERATOR_POINT`] with code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.projectGenerator"]]
//! id = "app"
//! title = "generator.title"            # keys of the plugin's messages
//! description = "generator.description"
//! icon = "package"
//! impl = "generator"
//! nameFrom = "url"                     # optional: the field whose last part names the project
//! minutes = 60                         # optional: how long making one may take, 5 when left out
//! schema = { type = "object", properties = { group = { type = "string", default = "com.example", title = "generator.group" } } }
//! ```
//!
//! The page asks `newProject/generators` (`{generators, location}`: the generators, and a
//! folder to make projects in by default), `newProject/choices` (`{generator, key, options}`)
//! for a field with `"x-choices" = "provider"` (also a list of strings: several are picked),
//! which calls the plugin's `choices` with `{key, options}` and answers `[{value, label?,
//! detail?, group?}]`, `newProject/pickLocation` for a folder picked by the user, and
//! `newProject/create` (`{generator, location, name, options}`). Creating makes the folder
//! `location/name` (which must not hold anything yet) and calls the plugin's `generate` with
//! `{directory, name, options}`; the plugin writes the project there. When it fails, a folder
//! it was given is removed again. The answer is the folder, `{path}`, for the page to open.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::Manifest;
use devforge_protocol::Router;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::projects::Shell;
use crate::sessions::from_value;

/// The platform's extension point for project generators.
pub const PROJECT_GENERATOR_POINT: &str = "org.devlive.devforge.platform.projectGenerator";
/// The method a generator answers the choices of a field with.
pub const CHOICES: &str = "choices";
/// The method a generator writes a project with.
pub const GENERATE: &str = "generate";
/// How long a generator may take for choices (it may read a service).
pub const CHOICES_TIMEOUT: Duration = Duration::from_secs(30);
/// The longest a generator may ask for.
const MAX_MINUTES: u64 = 120;
/// How long a generator may take to write a project, unless it says otherwise.
pub const GENERATE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// The most choices a field gets.
pub const MAX_CHOICES: usize = 5_000;

/// A contributed generator.
#[derive(Debug, Clone, PartialEq)]
pub struct GeneratorDef {
    pub plugin: PluginId,
    /// `<plugin>/<id>`.
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub implementation: String,
    pub schema: Value,
    /// The field, an address or a path, whose last part names the project.
    pub name_from: Option<String>,
    /// How long making a project may take.
    pub timeout: Duration,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(rename = "impl")]
    implementation: String,
    schema: Value,
    #[serde(default, rename = "nameFrom")]
    name_from: Option<String>,
    #[serde(default)]
    minutes: Option<u64>,
}

fn invalid(plugin: &PluginId, reason: impl Into<String>) -> Error {
    Error::new("plugin.contribution.invalid")
        .with("plugin", plugin.as_str())
        .with("contribution", PROJECT_GENERATOR_POINT)
        .with("reason", reason.into())
}

/// A `projectGenerator` extension of `manifest`'s plugin.
pub fn generator_def(manifest: &Manifest, payload: &Value) -> Result<GeneratorDef> {
    let plugin = manifest.id();
    let parsed: Payload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(plugin, e.to_string()))?;
    if parsed.id.is_empty() || parsed.id.contains('/') {
        return Err(invalid(plugin, "id must be a plain name"));
    }
    if parsed.implementation.is_empty() {
        return Err(invalid(plugin, "impl must not be empty"));
    }
    if parsed.schema.get("type") != Some(&json!("object")) {
        return Err(invalid(plugin, "schema must be an object schema"));
    }
    if let Some(field) = &parsed.name_from
        && parsed.schema["properties"][field]["type"] != "string"
    {
        return Err(invalid(
            plugin,
            "nameFrom must be a string field of the schema",
        ));
    }
    if parsed
        .minutes
        .is_some_and(|m| !(1..=MAX_MINUTES).contains(&m))
    {
        return Err(invalid(plugin, "minutes must be 1 to 120"));
    }
    Ok(GeneratorDef {
        plugin: plugin.clone(),
        id: format!("{plugin}/{}", parsed.id),
        title: parsed.title,
        description: parsed.description,
        icon: parsed.icon,
        implementation: parsed.implementation,
        schema: parsed.schema,
        name_from: parsed.name_from,
        timeout: parsed
            .minutes
            .map_or(GENERATE_TIMEOUT, |m| Duration::from_secs(m * 60)),
    })
}

/// Whether `name` can name a new folder: not empty, no separators, not `.` or `..`, no
/// characters some systems refuse.
pub fn valid_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name == name.trim_end_matches('.')
        && !name.chars().any(|c| {
            matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()
        })
}

/// The folder a new project called `name` goes in under `location`, checked: `location` an
/// existing folder, and nothing there under that name but, at most, an empty folder.
pub fn target(location: &Path, name: &str) -> Result<PathBuf> {
    if !valid_name(name) {
        return Err(Error::new("new-project.name-invalid").with("name", name));
    }
    if !location.is_absolute() || !location.is_dir() {
        return Err(
            Error::new("new-project.location-invalid").with("path", location.display().to_string())
        );
    }
    let folder = location.join(name.trim());
    let empty = |p: &Path| std::fs::read_dir(p).is_ok_and(|mut entries| entries.next().is_none());
    if folder.exists() && !(folder.is_dir() && empty(&folder)) {
        return Err(Error::new("new-project.exists").with("path", folder.display().to_string()));
    }
    Ok(folder)
}

/// The choices of a plugin's `choices` answer, as the page takes them.
pub fn choices_of(answer: &Value) -> Vec<Value> {
    let text = |v: &Value| v.as_str().map(str::to_string);
    let mut choices: Vec<Value> = answer["choices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|choice| choice["value"].as_str().is_some_and(|v| !v.is_empty()))
        .map(|choice| {
            json!({
                "value": choice["value"],
                "label": text(&choice["label"]),
                "detail": text(&choice["detail"]),
                "group": text(&choice["group"]),
            })
        })
        .collect();
    choices.truncate(MAX_CHOICES);
    choices
}

type Caller = dyn Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value> + Send + Sync;

/// The generators the plugins offer.
pub struct NewProjects {
    defs: RwLock<Vec<GeneratorDef>>,
    caller: OnceLock<Box<Caller>>,
    shell: Arc<dyn Shell>,
    /// Where new projects go by default.
    home: Option<PathBuf>,
}

impl std::fmt::Debug for NewProjects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewProjects")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Deserialize)]
struct ChoicesParams {
    generator: String,
    key: String,
    #[serde(default)]
    options: Value,
}

#[derive(Debug, Deserialize)]
struct CreateParams {
    generator: String,
    location: PathBuf,
    name: String,
    #[serde(default)]
    options: Value,
}

impl NewProjects {
    pub fn new(shell: Arc<dyn Shell>, home: Option<PathBuf>) -> Self {
        Self {
            defs: RwLock::default(),
            caller: OnceLock::new(),
            shell,
            home,
        }
    }

    /// How generators' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value>
        + Send
        + Sync
        + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn add(&self, def: GeneratorDef) {
        let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
        defs.retain(|known| known.id != def.id);
        defs.push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
        defs.retain(|def| &def.plugin != plugin);
    }

    fn get(&self, id: &str) -> Result<GeneratorDef> {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        defs.iter()
            .find(|def| def.id == id)
            .cloned()
            .ok_or_else(|| Error::new("new-project.generator-unknown").with("generator", id))
    }

    fn call(
        &self,
        def: &GeneratorDef,
        method: &str,
        args: &Value,
        timeout: Duration,
    ) -> Result<Value> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("new-project.unavailable"))?;
        caller(&def.plugin, &def.implementation, method, args, timeout)
    }

    /// `{generators, location}`: the generators by title id, and the default folder.
    pub fn list(&self) -> Value {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        let mut generators: Vec<Value> = defs
            .iter()
            .map(|def| {
                json!({ "id": def.id, "plugin": def.plugin, "title": def.title,
                        "description": def.description, "icon": def.icon, "schema": def.schema,
                        "nameFrom": def.name_from })
            })
            .collect();
        generators.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        json!({ "generators": generators, "location": self.home })
    }

    /// The choices of field `key` of `generator`'s form, given what it holds so far.
    pub fn choices(&self, generator: &str, key: &str, options: &Value) -> Result<Value> {
        let def = self.get(generator)?;
        if def.schema["properties"][key]["x-choices"] != "provider" {
            return Ok(json!([]));
        }
        let answer = self.call(
            &def,
            CHOICES,
            &json!({ "key": key, "options": options }),
            CHOICES_TIMEOUT,
        )?;
        Ok(Value::Array(choices_of(&answer)))
    }

    /// Makes the project `name` under `location` with `generator`: `{path}`.
    pub fn create(
        &self,
        generator: &str,
        location: &Path,
        name: &str,
        options: &Value,
    ) -> Result<Value> {
        let def = self.get(generator)?;
        let folder = target(location, name)?;
        let made = !folder.exists();
        std::fs::create_dir_all(&folder).map_err(|e| {
            Error::new("new-project.write-failed")
                .with("path", folder.display().to_string())
                .with("reason", e.to_string())
        })?;
        let args = json!({ "directory": folder, "name": name.trim(), "options": options });
        if let Err(error) = self.call(&def, GENERATE, &args, def.timeout) {
            let _ = if made {
                std::fs::remove_dir_all(&folder)
            } else {
                // The folder was there, empty: only what the generator put in it goes.
                std::fs::read_dir(&folder).map(|entries| {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        let _ = if path.is_dir() {
                            std::fs::remove_dir_all(path)
                        } else {
                            std::fs::remove_file(path)
                        };
                    }
                })
            };
            return Err(error);
        }
        Ok(json!({ "path": folder }))
    }

    /// Adds the `newProject/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("newProject/generators", move |_params, _context| {
            Ok(this.list())
        })?;
        let this = Arc::clone(self);
        router.request("newProject/choices", move |params, _context| {
            let params: ChoicesParams = from_value(params)?;
            this.choices(&params.generator, &params.key, &params.options)
        })?;
        let this = Arc::clone(self);
        router.request("newProject/pickLocation", move |_params, _context| {
            Ok(json!(this.shell.pick_folder()))
        })?;
        let this = Arc::clone(self);
        router.request("newProject/create", move |params, _context| {
            let params: CreateParams = from_value(params)?;
            this.create(
                &params.generator,
                &params.location,
                &params.name,
                &params.options,
            )
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "new_projects_test.rs"]
mod tests;
