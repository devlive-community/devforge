//! Run configurations: what a project runs, by type.
//!
//! A type says what a configuration of it holds (a JSON Schema object, from which the page
//! draws its form) and how it is started. Plugins declare types through
//! [`RUN_CONFIGURATION_TYPE_POINT`]:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.runConfigurationType"]]
//! id = "app"
//! title = "run.app.title"            # keys of the plugin's messages
//! description = "run.app.description"
//! icon = "play"
//! impl = "app"                       # asked `launch` (see below)
//! schema = { type = "object", properties = { mainClass = { type = "string", minLength = 1, title = "run.app.mainClass" } }, required = ["mainClass"] }
//! ```
//!
//! To start a configuration the plugin's code is asked `launch` with `{project, configuration:
//! {name, type, options}}` and answers `{command, args?, env?, cwd?}`: `command` an absolute
//! path or a program on the `PATH`, `cwd` the project folder when left out. The platform has
//! one type of its own, [`COMMAND_TYPE`], a program with arguments.
//!
//! A type that can be debugged names its debugger (`debugger = "sample"`), the type of a
//! debug adapter (see [`crate::debugger`]). To debug a configuration its code is asked `debug`
//! with the same arguments and answers `{request, arguments, launch?, waitFor?, waitSeconds?}`:
//! `request` is `launch` or `attach` with the adapter's own `arguments`; `launch`, in `launch`'s
//! answer's shape, a program the platform starts first, such as one waiting for a debugger, and
//! `waitFor`, text the program writes once the adapter can be reached, within `waitSeconds` when
//! it builds something first.
//!
//! A type whose programs already run elsewhere, which a debugger only attaches to, says so
//! (`attaches = true`): starting a configuration of it always debugs it, `launch` is not asked.
//!
//! A type that runs tests says so (`tests = true`): its program reports them as it runs them
//! (see [`crate::test_events`]) and the console shows them as a tree. `launch` and `debug` are
//! then also given `tests`, the ids of the tests to run again (the failed ones of a previous
//! run) when only those are wanted, and the code is asked `locate` (`{project, location}`, a
//! test's `location` as the program reported it) for where the test is written: `{path,
//! line?}`, the line counted from 1.
//!
//! A type that can make a configuration from where the user is says so (`produces = true`):
//! to run the file being edited its code is asked `produce` with `{project, path, text, line}`
//! (`text` as edited, `line` the cursor's, counted from 0) and answers `{name, options}`, or
//! `null` when there is nothing of its kind there. Types that run tests are asked first, so
//! that inside a test the test runs. Such a configuration is not written to the project: it
//! is kept, as temporary, until the user saves it or [`TEMPORARY_LIMIT`] newer ones push it out.
//!
//! A type that runs tests may also be asked for those in a folder (`folders = true`), see
//! [`crate::run_items`].
//!
//! To show in the editor which lines can be run, such a type lists the file name endings it knows
//! (`places = [".java"]`); its code is then asked `places` with `{project, path, text}` and
//! answers `{places: [{line, name}]}`: lines (counted from 0) for which `produce` makes a
//! configuration, and its name. A type that runs tests adds `location` to a place, the same
//! value its runner reports for the test there, so that the editor can show how it last ended.
//!
//! A language that needs no code of its own to know its tests and programs says how to find and
//! run them with `rules` instead of `impl`, see [`crate::run_rules`].
//!
//! A type that runs in a way of its own what another type runs too names that type
//! (`insteadOf = ["com.example.app/plain"]`): where both have a place on a line only its own is
//! told, and it is asked `produce` before it.
//!
//! A type whose programs serve HTTP says how they write where (`addresses`, see
//! [`crate::run_addresses`]).
//!
//! A type whose programs come from the project's sources says so (`builds = true`): before a run
//! its code is asked `module` with `{project, configuration}` and answers `{module, tests}`, the
//! module (as in the project model) whose classes run and whether its tests do, or null. The
//! build system that module belongs to brings them up to date. Build systems are contributions
//! to [`BUILD_SYSTEM_POINT`], `{id, impl}`, where `id` is the key of the module's `properties`
//! their importer writes; asked `build` with `{project, module, tests}` their code answers a
//! command as `launch` does, or null when there is nothing to build. One that also builds whole
//! projects names what it can do (`actions = ["build", "rebuild", "clean"]`): asked `make` with
//! `{project, action}` it answers `{steps}`, such commands to run one after the other, none when
//! the project is not one of its.
//!
//! A type whose programs can tell what their threads do says so (`threads = true`): its code is
//! asked `threads` with `{project, pid, program}`, the process and the program it was started
//! with, and answers `{text, deadlock?}`: the threads, and those that wait for each other for
//! good, both for the console to show.
//!
//! A project keeps its configurations in `.devforge/run/`, one TOML file each, so they can be
//! shared with the project:
//!
//! ```toml
//! name = "Server"
//! type = "com.example.sample/app"
//!
//! [options]
//! mainClass = "com.example.Main"
//! ```
//!
//! `target = "Box"` has it run on an execution target of the project (see
//! [`crate::execution_targets`]) rather than on this computer.
//!
//! `before = ["Build"]` names configurations that run to their end first, and `envFiles =
//! [".env"]` files of environment variables (see [`crate::env_files`]); neither is told to the
//! type's code. The platform's [`GROUP_TYPE`] starts several configurations together.
//!
//! The files are read each time they are listed, so edits made outside the IDE show at once.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::Manifest;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::coverage::Measurer;
use crate::execution_targets::TargetType;
use crate::i18n::PLATFORM;
use crate::run_rules::Rules;

/// The platform's extension point for run configuration types.
pub const RUN_CONFIGURATION_TYPE_POINT: &str = "org.devlive.devforge.platform.runConfigurationType";
/// The platform's own type: a program with arguments.
pub const COMMAND_TYPE: &str = "org.devlive.devforge.platform/command";
/// The platform's type that starts other configurations together.
pub const GROUP_TYPE: &str = "org.devlive.devforge.platform/group";
/// Where a project keeps its configurations, under its folder.
pub const FOLDER: &str = ".devforge/run";
/// The method a type's code is asked to start a configuration.
pub const LAUNCH: &str = "launch";
/// The method a type's code is asked to debug a configuration.
pub const DEBUG: &str = "debug";
/// The method a test type's code is asked where a test is written.
pub const LOCATE: &str = "locate";
/// The method a type's code is asked for a configuration of what is at a place of a file.
pub const PRODUCE: &str = "produce";
/// Build systems: what compiles a module before it runs.
pub const BUILD_SYSTEM_POINT: &str = "org.devlive.devforge.platform.buildSystem";
/// The method a type's code is asked which module a configuration runs.
pub const MODULE: &str = "module";
/// The method a build system's code is asked how to build a module.
pub const BUILD: &str = "build";
/// The method a build system's code is asked how to build a project.
pub const MAKE: &str = "make";
/// The method a type's code is asked which lines of a file it can run.
pub const PLACES: &str = "places";
/// The method the code of a type with an `sdk` is asked, before anything starts, whether a
/// configuration (`{project, configuration}`) has one to run with; its error says what is missing.
pub const SDK: &str = "sdk";
/// The method a test type's code is asked for a configuration of the tests in a folder.
pub const FOLDER_TESTS: &str = "folder";
/// The method a type's code is asked what the threads of a program do.
pub const THREADS: &str = "threads";
/// Temporary configurations a project keeps, at most.
pub const TEMPORARY_LIMIT: usize = 5;

/// How a type's configurations are started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Starter {
    /// The platform runs the program the options name.
    Command,
    /// The platform starts the configurations the options name (see [`crate::run_order`]).
    Group,
    /// The plugin's code is asked [`LAUNCH`].
    Code { implementation: String },
    /// Rules of the manifest say what it would be asked (see [`crate::run_rules`]).
    Rules(Arc<Rules>),
}

/// A run configuration type.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeDef {
    pub plugin: PluginId,
    /// Unique: `<plugin>/<id>`.
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub schema: Value,
    pub starter: Starter,
    /// The type of the debug adapter that debugs its configurations, if they can be.
    pub debugger: Option<String>,
    /// Whether its configurations run tests and report them.
    pub tests: bool,
    /// Whether its code makes configurations from a place of a file ([`PRODUCE`]).
    pub produces: bool,
    /// The endings of the files whose lines its code says it can run ([`PLACES`]).
    pub places: Vec<String>,
    /// Whether its code makes configurations of the tests in a folder ([`FOLDER_TESTS`]).
    pub folders: bool,
    /// The kind of SDK it needs, such as `jdk`: its code is asked [`SDK`] before a start.
    pub sdk: Option<String>,
    /// Whether what it runs is built from the project's sources first ([`MODULE`]).
    pub builds: bool,
    /// Whether its programs run already and are only debugged.
    pub attaches: bool,
    /// Whether its code tells what the threads of a program do ([`THREADS`]).
    pub threads: bool,
    /// The types whose places it takes over.
    pub instead_of: Vec<String>,
    /// How its programs write where they listen ([`crate::run_addresses`]).
    pub addresses: Vec<String>,
}

impl TypeDef {
    fn info(&self) -> Value {
        // The form of a type of rules has texts of the platform.
        let ruled = matches!(self.starter, Starter::Rules(_));
        json!({
            "schemaPlugin": if ruled { PLATFORM } else { self.plugin.as_str() },
            "id": self.id,
            "plugin": self.plugin,
            "title": self.title,
            "description": self.description,
            "icon": self.icon,
            "schema": self.schema,
            "debugger": self.debugger,
            "tests": self.tests,
            "produces": self.produces,
            "attaches": self.attaches,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TypePayload {
    id: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    schema: Option<Value>,
    #[serde(rename = "impl", default)]
    implementation: String,
    #[serde(default)]
    rules: Option<Value>,
    #[serde(default)]
    debugger: Option<String>,
    #[serde(default)]
    tests: bool,
    #[serde(default)]
    produces: bool,
    #[serde(default)]
    places: Vec<String>,
    #[serde(default)]
    folders: bool,
    #[serde(default)]
    sdk: Option<String>,
    #[serde(default)]
    builds: bool,
    #[serde(default)]
    attaches: bool,
    #[serde(default)]
    threads: bool,
    #[serde(default)]
    instead_of: Vec<String>,
    #[serde(default)]
    addresses: Vec<String>,
}

/// A build system a plugin contributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildSystem {
    pub plugin: PluginId,
    /// The key of the `properties` of the modules it builds.
    pub id: String,
    pub implementation: String,
    /// What it does with a whole project.
    pub actions: Vec<BuildAction>,
}

/// What a build system does with a whole project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BuildAction {
    /// Compiles what changed, tests too.
    Build,
    /// Compiles everything again.
    Rebuild,
    /// Removes what builds made.
    Clean,
    /// Looks for problems in the code, as a code quality tool does.
    Check,
    /// Compiles one module and those it depends on. Not declared: a system that builds modules
    /// before they run does it.
    Module,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BuildSystemPayload {
    id: String,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    actions: Vec<BuildAction>,
}

/// A plugin's contribution `payload` to [`BUILD_SYSTEM_POINT`].
pub fn build_system(plugin: &PluginId, payload: &Value) -> Result<BuildSystem> {
    let parsed: BuildSystemPayload = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", BUILD_SYSTEM_POINT)
            .with("reason", e.to_string())
    })?;
    Ok(BuildSystem {
        plugin: plugin.clone(),
        id: parsed.id,
        implementation: parsed.implementation,
        actions: parsed.actions,
    })
}

fn invalid(plugin: &PluginId, reason: impl Into<String>) -> Error {
    Error::new("plugin.contribution.invalid")
        .with("plugin", plugin.as_str())
        .with("contribution", RUN_CONFIGURATION_TYPE_POINT)
        .with("reason", reason.into())
}

/// A run configuration type extension of `manifest`'s plugin.
pub fn type_def(manifest: &Manifest, payload: &Value) -> Result<TypeDef> {
    let plugin = manifest.id();
    let mut parsed: TypePayload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(plugin, e.to_string()))?;
    let rules = match &parsed.rules {
        Some(rules) => {
            let needs_code = !parsed.implementation.is_empty()
                || parsed.schema.is_some()
                || parsed.debugger.is_some()
                || parsed.sdk.is_some()
                || parsed.builds
                || parsed.threads;
            if needs_code {
                return Err(invalid(
                    plugin,
                    "a type with rules has no impl, schema, debugger, sdk, builds or threads",
                ));
            }
            if parsed.places.is_empty() {
                return Err(invalid(plugin, "rules needs places"));
            }
            let rules = Rules::read(rules, parsed.tests, parsed.folders);
            let rules = rules.map_err(|reason| invalid(plugin, reason))?;
            parsed.produces = true;
            parsed.schema = Some(rules.schema());
            Some(Arc::new(rules))
        }
        None => None,
    };
    if parsed.id.is_empty() || parsed.id.contains('/') {
        return Err(invalid(plugin, "id must be a plain name"));
    }
    if parsed.implementation.is_empty() && rules.is_none() {
        return Err(invalid(plugin, "impl must not be empty"));
    }
    let Some(schema) = parsed.schema.filter(|s| s["type"] == "object") else {
        return Err(invalid(plugin, "schema must be an object schema"));
    };
    if !parsed.places.is_empty() && !parsed.produces {
        return Err(invalid(plugin, "places needs produces"));
    }
    if parsed.folders && (!parsed.tests || parsed.places.is_empty()) {
        return Err(invalid(plugin, "folders needs tests and places"));
    }
    if parsed.attaches && parsed.debugger.is_none() {
        return Err(invalid(plugin, "attaches needs debugger"));
    }
    for pattern in &parsed.addresses {
        crate::run_addresses::compile(pattern).map_err(|reason| invalid(plugin, reason))?;
    }
    Ok(TypeDef {
        plugin: plugin.clone(),
        id: format!("{plugin}/{}", parsed.id),
        title: parsed.title,
        description: parsed.description,
        icon: parsed.icon,
        schema,
        starter: match rules {
            Some(rules) => Starter::Rules(rules),
            None => Starter::Code {
                implementation: parsed.implementation,
            },
        },
        debugger: parsed.debugger.filter(|d| !d.trim().is_empty()),
        tests: parsed.tests,
        produces: parsed.produces,
        places: parsed.places,
        folders: parsed.folders,
        sdk: parsed.sdk,
        builds: parsed.builds,
        attaches: parsed.attaches,
        threads: parsed.threads,
        instead_of: parsed.instead_of,
        addresses: parsed.addresses,
    })
}

/// The platform's [`COMMAND_TYPE`].
pub fn command_type() -> TypeDef {
    TypeDef {
        plugin: PluginId::parse(PLATFORM).expect("the platform id is valid"),
        id: COMMAND_TYPE.to_string(),
        title: "run.command.title".into(),
        description: Some("run.command.description".into()),
        icon: Some("terminal".into()),
        schema: json!({
            "type": "object",
            "properties": {
                "program": {
                    "type": "string", "minLength": 1, "x-choices": "file",
                    "title": "run.command.program",
                    "description": "run.command.programHint", "x-order": 1
                },
                "arguments": {
                    "type": "array", "items": { "type": "string" }, "default": [],
                    "title": "run.command.arguments",
                    "description": "run.command.argumentsHint", "x-order": 2
                },
                "workingDirectory": {
                    "type": "string", "default": "", "x-choices": "directory",
                    "title": "run.command.workingDirectory",
                    "description": "run.command.workingDirectoryHint", "x-order": 3
                },
                "environment": {
                    "type": "array", "items": { "type": "string" }, "default": [],
                    "title": "run.command.environment",
                    "description": "run.command.environmentHint", "x-order": 4
                }
            },
            "required": ["program"]
        }),
        starter: Starter::Command,
        debugger: None,
        tests: false,
        produces: false,
        places: Vec::new(),
        folders: false,
        sdk: None,
        builds: false,
        attaches: false,
        threads: false,
        instead_of: Vec::new(),
        addresses: Vec::new(),
    }
}

/// The platform's [`GROUP_TYPE`].
pub fn group_type() -> TypeDef {
    TypeDef {
        id: GROUP_TYPE.to_string(),
        title: "run.group.title".into(),
        description: Some("run.group.description".into()),
        icon: Some("layers".into()),
        schema: json!({
            "type": "object",
            "properties": {
                "configurations": {
                    "type": "array", "items": { "type": "string" }, "minItems": 1, "default": [],
                    "x-choices": "provider",
                    "title": "run.group.configurations",
                    "description": "run.group.configurationsHint", "x-order": 1
                }
            },
            "required": ["configurations"]
        }),
        starter: Starter::Group,
        ..command_type()
    }
}

/// A configuration as stored and as the page sees it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Configuration {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default = "empty_options")]
    pub options: Value,
    /// The execution target it runs on; this computer when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The configurations that run to their end first, in this order (see [`crate::run_order`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before: Vec<String>,
    /// The files it takes environment variables from (see [`crate::env_files`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_files: Vec<String>,
}

fn empty_options() -> Value {
    json!({})
}

/// A file of the folder that could not be read.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub file: String,
    pub error: Value,
}

/// What `run/configurations` answers.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub configurations: Vec<Configuration>,
    pub problems: Vec<Problem>,
    /// Made from places of files and not saved, newest first.
    pub temporary: Vec<Configuration>,
}

/// The types there are.
#[derive(Debug)]
pub struct RunTypes {
    defs: RwLock<Vec<TypeDef>>,
    build_systems: RwLock<Vec<BuildSystem>>,
    measurers: RwLock<Vec<Measurer>>,
    targets: RwLock<Vec<TargetType>>,
}

impl Default for RunTypes {
    fn default() -> Self {
        Self {
            defs: RwLock::new(vec![command_type(), group_type()]),
            build_systems: RwLock::default(),
            measurers: RwLock::default(),
            targets: RwLock::default(),
        }
    }
}

impl RunTypes {
    pub fn add(&self, def: TypeDef) {
        let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
        defs.retain(|d| d.id != def.id);
        defs.push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.defs
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.plugin != plugin || d.starter == Starter::Command);
        self.build_systems
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|b| &b.plugin != plugin);
        self.measurers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|m| &m.plugin != plugin);
        self.targets
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|t| &t.plugin != plugin);
    }

    pub fn add_target_type(&self, target: TargetType) {
        self.targets
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(target);
    }

    /// The types of execution targets.
    pub fn target_types(&self) -> Vec<TargetType> {
        self.targets
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    pub fn add_measurer(&self, measurer: Measurer) {
        self.measurers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(measurer);
    }

    /// What measures the coverage of configurations of type `id`, if anything does.
    pub fn measurer_of(&self, id: &str) -> Option<Measurer> {
        self.measurers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|m| m.types.iter().any(|t| t == id))
            .cloned()
    }

    pub fn add_build_system(&self, system: BuildSystem) {
        self.build_systems
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(system);
    }

    /// The build system of `module`, an entity of the project model.
    pub fn build_system_of(&self, module: &Value) -> Option<BuildSystem> {
        self.build_systems
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|b| module["properties"][&b.id].is_object())
            .cloned()
    }

    /// The build systems that do `action` with a whole project.
    pub fn build_systems_for(&self, action: BuildAction) -> Vec<BuildSystem> {
        self.build_systems
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|b| b.actions.contains(&action))
            .cloned()
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<TypeDef> {
        self.defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|d| d.id == id)
            .cloned()
    }

    /// What `run/types` answers.
    pub fn list(&self) -> Vec<Value> {
        self.defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .map(TypeDef::info)
            .collect()
    }

    /// The types that make configurations from places of files: those that run tests first,
    /// then those that stand in for others.
    pub fn producers(&self) -> Vec<TypeDef> {
        let mut found: Vec<TypeDef> = self
            .defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|d| d.produces)
            .cloned()
            .collect();
        found.sort_by_key(|d| (!d.tests, d.instead_of.is_empty()));
        found
    }

    /// Of [`Self::producers`], those that say which lines of the file at `path` they can run.
    pub fn placers(&self, path: &Path) -> Vec<TypeDef> {
        let mut found = self.producers_for(path);
        found.retain(|d| !d.places.is_empty());
        found
    }

    /// Of [`Self::producers`], those for the file at `path`: a type that names the files it runs
    /// lines of is not asked about others, which it might take for its own.
    pub fn producers_for(&self, path: &Path) -> Vec<TypeDef> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let mut found = self.producers();
        let named = |d: &TypeDef| d.places.iter().any(|e| name.ends_with(&e.to_lowercase()));
        found.retain(|d| d.places.is_empty() || named(d));
        found
    }

    /// Whether `configuration` names a known type and its options suit the type.
    pub fn check(&self, configuration: &Configuration) -> Result<TypeDef> {
        if configuration.name.trim().is_empty() {
            return Err(Error::new("run.configuration.no-name"));
        }
        let def = self.get(&configuration.kind).ok_or_else(|| {
            Error::new("run.type.unknown").with("type", configuration.kind.clone())
        })?;
        devforge_settings::validate(&def.schema, &configuration.options).map_err(|e| {
            Error::new("run.configuration.invalid")
                .with("name", configuration.name.clone())
                .caused_by(e)
        })?;
        Ok(def)
    }
}

/// The configuration folder of the project at `root`.
pub fn folder(root: &Path) -> PathBuf {
    root.join(FOLDER)
}

fn io_error(code: &'static str, path: &Path, error: &std::io::Error) -> Error {
    Error::new(code)
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// The configurations stored for the project at `root`, by name, each with its file.
fn read_all(root: &Path) -> (BTreeMap<String, (PathBuf, Configuration)>, Vec<Problem>) {
    let mut found = BTreeMap::new();
    let mut problems = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder(root)) else {
        return (found, problems);
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "toml") && p.is_file())
        .collect();
    files.sort();
    for file in files {
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let read = std::fs::read_to_string(&file)
            .map_err(|e| io_error("run.configuration.unreadable", &file, &e))
            .and_then(|text| {
                let value: toml::Value = toml::from_str(&text).map_err(|e| {
                    Error::new("run.configuration.malformed")
                        .with("path", file.display().to_string())
                        .with("reason", e.to_string())
                })?;
                let json = serde_json::to_value(value).unwrap_or(Value::Null);
                serde_json::from_value::<Configuration>(json).map_err(|e| {
                    Error::new("run.configuration.malformed")
                        .with("path", file.display().to_string())
                        .with("reason", e.to_string())
                })
            });
        match read {
            Ok(configuration) if found.contains_key(&configuration.name) => {
                problems.push(Problem {
                    file: name,
                    error: error_value(
                        &Error::new("run.configuration.duplicate")
                            .with("name", configuration.name.clone()),
                    ),
                });
            }
            Ok(configuration) => {
                found.insert(configuration.name.clone(), (file, configuration));
            }
            Err(error) => problems.push(Problem {
                file: name,
                error: error_value(&error),
            }),
        }
    }
    (found, problems)
}

fn error_value(error: &Error) -> Value {
    serde_json::to_value(error).unwrap_or(Value::Null)
}

/// The configurations of the project at `root`, by name.
pub fn list(root: &Path) -> Listing {
    let (found, problems) = read_all(root);
    Listing {
        configurations: found.into_values().map(|(_, c)| c).collect(),
        problems,
        temporary: Vec::new(),
    }
}

/// The configuration of the project at `root` called `name`.
pub fn find(root: &Path, name: &str) -> Result<Configuration> {
    read_all(root)
        .0
        .remove(name)
        .map(|(_, c)| c)
        .ok_or_else(|| Error::new("run.configuration.unknown").with("name", name))
}

/// A file name for a configuration called `name`: letters, digits, `-` and `_` kept, the rest
/// `_`.
fn file_stem(name: &str) -> String {
    let stem: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if stem.is_empty() {
        "configuration".into()
    } else {
        stem
    }
}

/// Stores `configuration` for the project at `root`, replacing the one called `previous` (or
/// its own name). Another configuration may not have its name.
pub fn save(root: &Path, configuration: &Configuration, previous: Option<&str>) -> Result<()> {
    let (found, _) = read_all(root);
    let replaced = previous.unwrap_or(&configuration.name);
    if configuration.name != replaced && found.contains_key(&configuration.name) {
        return Err(Error::new("run.configuration.exists").with("name", configuration.name.clone()));
    }
    let dir = folder(root);
    std::fs::create_dir_all(&dir)
        .map_err(|e| io_error("run.configuration.unwritable", &dir, &e))?;
    let old = found.get(replaced).map(|(file, _)| file.clone());
    let file = match &old {
        // Renaming keeps the file when it still fits; otherwise a new one is chosen.
        Some(file)
            if file.file_stem().and_then(|s| s.to_str())
                == Some(file_stem(&configuration.name).as_str()) =>
        {
            file.clone()
        }
        _ => {
            let stem = file_stem(&configuration.name);
            let taken = |path: &Path| path.exists() && Some(path) != old.as_deref();
            let mut file = dir.join(format!("{stem}.toml"));
            let mut n = 2;
            while taken(&file) {
                file = dir.join(format!("{stem}-{n}.toml"));
                n += 1;
            }
            file
        }
    };
    let value: toml::Value =
        serde_json::from_value(serde_json::to_value(configuration).unwrap_or(Value::Null))
            .map_err(|e| {
                Error::new("run.configuration.invalid")
                    .with("name", configuration.name.clone())
                    .with("reason", e.to_string())
            })?;
    let text = toml::to_string_pretty(&value).map_err(|e| {
        Error::new("run.configuration.invalid")
            .with("name", configuration.name.clone())
            .with("reason", e.to_string())
    })?;
    let partial = file.with_extension("toml.part");
    std::fs::write(&partial, text)
        .and_then(|()| std::fs::rename(&partial, &file))
        .map_err(|e| io_error("run.configuration.unwritable", &file, &e))?;
    if let Some(old) = old
        && old != file
    {
        std::fs::remove_file(&old)
            .map_err(|e| io_error("run.configuration.unwritable", &old, &e))?;
    }
    Ok(())
}

/// Removes the configuration called `name` of the project at `root`.
pub fn delete(root: &Path, name: &str) -> Result<()> {
    let (mut found, _) = read_all(root);
    let (file, _) = found
        .remove(name)
        .ok_or_else(|| Error::new("run.configuration.unknown").with("name", name))?;
    std::fs::remove_file(&file).map_err(|e| io_error("run.configuration.unwritable", &file, &e))
}

#[cfg(test)]
#[path = "run_configurations_test.rs"]
mod tests;
