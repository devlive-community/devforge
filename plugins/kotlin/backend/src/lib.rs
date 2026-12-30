//! The Kotlin plugin's own code.
//!
//! - Main functions and tests are found in the sources themselves (see [`source`] and
//!   [`project`]) and started by the plugins that start Java's: the JVM plugin's service
//!   [`LAUNCHER`] and the Java test plugin's [`TESTER`].
//! - They are debugged by the plugin's own debug adapter (`lib/kotlin-debugger.jar`), which knows
//!   what the Kotlin compiler makes of a file: classes of other names, functions inlined into
//!   each other.
//! - Completion, errors and the like come from a language server on this machine: the program the
//!   setting [`OWN_SERVER`] names, else `kotlin-lsp` on the `PATH`. Without one a Kotlin file is
//!   only colored.

pub mod project;
pub mod source;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_native::chosen::{asked, chosen, detected, on_path as on_the_path};
use devforge_process_sdk::test_folder::{TestFolder, shared_start};
use devforge_process_sdk::{Cx, Host, NOTICE_DISMISSED, Plugin, SETTINGS_CHANGED};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::source::Source;

/// The JVM plugin's service starting main classes.
pub const LAUNCHER: &str = "devforge:jvm/launcher@1.0.0";
/// The Java test plugin's service running tests on the JUnit Platform.
pub const TESTER: &str = "devforge:java-test/tests@1.0.0";
/// The language server's id in the manifest, and its implementation's.
const SERVER: &str = "kotlin";
const SERVER_CODE: &str = "server";
/// The implementations of the run configuration types.
const RUN: &str = "run";
const TESTS: &str = "tests";
/// The implementation of the debug adapter, its jar in the package and the JDK it needs.
const DEBUGGER: &str = "debugger";
/// The implementation that finds the programs the settings name.
const SETTINGS: &str = "settings";
const DEBUGGER_JAR: &str = "lib/kotlin-debugger.jar";
const DEBUGGER_JAVA: u32 = 17;
/// The language server's program.
const SERVER_PROGRAM: &str = "kotlin-lsp";
/// The setting naming the language server's program.
const OWN_SERVER: &str = "kotlin.server";
/// The notice that there is no language server.
const MISSING: &str = "missing-server";
/// A launcher may have to be downloaded before tests start.
const TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Default)]
pub struct KotlinPlugin {
    /// The plugin's package folder.
    dir: Option<PathBuf>,
    /// The projects with Kotlin files open that no server was there for.
    waiting: Arc<Mutex<BTreeSet<PathBuf>>>,
    /// Whether the user was told of it and does not want to hear it again until the next start.
    refused: Arc<AtomicBool>,
}

#[derive(Debug, Deserialize)]
struct RunArgs {
    project: PathBuf,
    configuration: Configuration,
    /// The ids of the only tests to run.
    #[serde(default)]
    tests: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Configuration {
    options: Value,
}

#[derive(Debug, Deserialize)]
struct SourceArgs {
    path: PathBuf,
    text: String,
    #[serde(default)]
    line: usize,
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

fn on_path(name: &str) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| endings.iter().map(move |e| dir.join(format!("{name}{e}"))))
        .find(|candidate| candidate.is_file())
}

/// How the IDE starts the language server: `own`, the user's choice, else `found`.
fn server(own: &str, found: Option<PathBuf>) -> Result<Value> {
    let program = match own.trim() {
        "" => found,
        own => Some(
            chosen(Path::new(own), &[SERVER_PROGRAM])
                .ok_or_else(|| Error::new("kotlin.server-missing").with("path", own))?,
        ),
    };
    Ok(match program {
        Some(program) => json!({ "command": program, "args": ["--stdio"] }),
        None => json!({ "waiting": true }),
    })
}

/// The configuration of the main function at `line`, else of the first.
fn produce_main(source: &Source, line: usize) -> Option<Value> {
    let around = |main: &&source::Place| (main.first..=main.last).contains(&line);
    let main = source.mains.iter().find(around).or(source.mains.first())?;
    Some(json!({ "name": main.class, "options": { "mainClass": source.full(&main.class) } }))
}

fn test_name(place: &source::Place) -> String {
    let class = place.class.replace('$', ".");
    match &place.function {
        Some(function) => format!("{class}.{function}"),
        None => class,
    }
}

/// The configuration of the test, or the class with tests, at `line`.
fn produce_test(source: &Source, line: usize) -> Option<Value> {
    let place = source.test_at(line)?;
    let class = source.full(&place.class);
    let options = match &place.function {
        Some(name) => json!({ "scope": "method", "className": class, "methodName": name }),
        None => json!({ "scope": "class", "className": class }),
    };
    Some(json!({ "name": test_name(place), "options": options }))
}

/// The lines that run something, and what the test runner calls the tests there.
fn places(implementation: &str, source: &Source) -> Vec<Value> {
    if implementation == RUN {
        let mains = source.mains.iter();
        return mains
            .map(|main| json!({ "line": main.line, "name": main.class }))
            .collect();
    }
    let classes = source.classes.iter().filter(|c| source.has_tests(c));
    let mut all: Vec<_> = classes.chain(&source.tests).collect();
    all.sort_by_key(|place| place.line);
    all.into_iter()
        .map(|place| {
            let mut location = json!({ "class": source.full(&place.class) });
            if let Some(function) = &place.function {
                location["method"] = json!(function);
            }
            json!({ "line": place.line, "name": test_name(place), "location": location })
        })
        .collect()
}

impl KotlinPlugin {
    /// The plugin in the package folder the IDE told its process.
    pub fn new() -> Self {
        Self {
            dir: std::env::var_os("DEVFORGE_PLUGIN_DIR").map(PathBuf::from),
            ..Self::default()
        }
    }

    fn model(host: &Host, project: &Path) -> Result<Value> {
        let info = host.request("workspace/get", json!({ "project": project }))?;
        let model = info["project"].clone();
        if model.is_null() {
            return Err(Error::new("kotlin.no-model"));
        }
        Ok(model)
    }

    /// Has the plugin that starts such programs answer `method` for a configuration, whose module
    /// is found here: a Kotlin class may be in a file, and a folder, of any name.
    fn start(host: &Host, implementation: &str, method: &str, args: RunArgs) -> Result<Value> {
        let mut options = args.configuration.options;
        let model = Self::model(host, &args.project)?;
        let main = implementation == RUN;
        let text = |key: &str| options[key].as_str().unwrap_or_default().trim().to_string();
        let class = text(if main { "mainClass" } else { "className" });
        let one = main || matches!(text("scope").as_str(), "" | "class" | "method");
        if text("module").is_empty() && one && !class.is_empty() {
            let kind = if main { "main" } else { "test" };
            let module = project::module_of(&model, kind, &class)
                .ok_or_else(|| Error::new("kotlin.class-not-found").with("class", class))?;
            options["module"] = json!(module);
        }
        let mut answer = host.call_service(
            if main { LAUNCHER } else { TESTER },
            method,
            json!({ "project": args.project, "options": options, "tests": args.tests }),
            TIMEOUT,
        )?;
        if method == "debug" {
            let sources: Vec<PathBuf> = project::roots(&model)
                .into_iter()
                .map(|(_, _, path)| path)
                .collect();
            answer["arguments"]["sources"] = json!(sources);
        }
        Ok(answer)
    }

    fn choices(host: &Host, args: &Value) -> Result<Value> {
        if args["key"] != "mainClass" {
            let project = json!({ "project": args["project"], "key": args["key"] });
            return host.call_service(LAUNCHER, "choices", project, TIMEOUT);
        }
        let project = Path::new(args["project"].as_str().unwrap_or_default());
        let choices: Vec<Value> = project::main_classes(&Self::model(host, project)?)
            .into_iter()
            .map(|(class, module)| json!({ "value": class, "detail": module }))
            .collect();
        Ok(json!({ "choices": choices }))
    }

    /// The configuration of the tests in a folder: those of the package its sources share, or of
    /// the module when they share none.
    fn folder(host: &Host, folder: &TestFolder) -> Result<Option<Value>> {
        let classes: Vec<(String, String)> = folder
            .found(|path, text| {
                let source = source::of(path, text)?;
                let class = source.classes.iter().find(|c| source.has_tests(c))?;
                let full = source.full(&class.class);
                Some((full, source.package.clone().unwrap_or_default()))
            })
            .collect();
        let Some(package) = shared_start(classes.iter().map(|(_, p)| p.as_str()), ".") else {
            return Ok(None);
        };
        let model = Self::model(host, &folder.project)?;
        let modules: BTreeSet<String> = classes
            .iter()
            .filter_map(|(class, _)| project::module_of(&model, "test", class))
            .collect();
        let mut modules = modules.into_iter();
        let (Some(module), None, Some(name)) = (modules.next(), modules.next(), folder.name())
        else {
            return Ok(None);
        };
        let options = if package.is_empty() {
            json!({ "scope": "module", "module": module })
        } else {
            json!({ "scope": "package", "packageName": package, "module": module })
        };
        Ok(Some(json!({ "name": name, "options": options })))
    }

    fn locate(host: &Host, args: &Value) -> Result<Value> {
        let project = Path::new(args["project"].as_str().unwrap_or_default());
        let class = args["location"]["class"].as_str().unwrap_or_default();
        let method = args["location"]["method"].as_str();
        let (path, line) = project::locate(&Self::model(host, project)?, class, method)
            .ok_or_else(|| Error::new("kotlin.source-not-found"))?;
        Ok(json!({ "path": path, "line": line + 1 }))
    }

    /// How to start the debug adapter.
    fn adapter(&self, host: &Host) -> Result<Value> {
        let jar = self
            .dir
            .as_deref()
            .map(|dir| dir.join(DEBUGGER_JAR))
            .filter(|jar| jar.is_file())
            .ok_or_else(|| Error::new("kotlin.debugger-missing"))?;
        let wanted = json!({ "atLeast": DEBUGGER_JAVA });
        let found = host.call_service(LAUNCHER, "java", wanted, TIMEOUT)?;
        Ok(json!({ "command": found["java"], "args": ["-jar", jar] }))
    }

    fn launch_server(&self, host: &Host, args: &Value) -> Result<Value> {
        let own = host.setting(OWN_SERVER).ok().flatten();
        let own = own.as_ref().and_then(Value::as_str).unwrap_or_default();
        let answer = server(own, on_path(SERVER_PROGRAM));
        // Asked again when the setting changes.
        if let Some(project) = args["project"].as_str()
            && !answer.as_ref().is_ok_and(|a| a["command"].is_string())
        {
            let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
            waiting.insert(PathBuf::from(project));
            // A wrong choice is told as the error it is.
            if answer.is_ok() && !self.refused.load(Ordering::SeqCst) {
                let notice = json!({ "id": MISSING, "tone": "info", "message": "missing.server" });
                told(host.notice_project(Path::new(project), notice));
            }
        }
        answer
    }
}

/// What fails here has no one to be told to but the log.
fn told(done: Result<()>) {
    if let Err(error) = done {
        eprintln!("devforge-kotlin: {error}");
    }
}

impl Plugin for KotlinPlugin {
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            (SERVER_CODE, "launch") => self.launch_server(host, &args),
            (SETTINGS, "detect") => {
                let uses = asked(&args).and_then(|path| chosen(&path, &[SERVER_PROGRAM]));
                Ok(detected(&on_the_path(&[SERVER_PROGRAM]), uses))
            }
            (DEBUGGER, "adapter") => self.adapter(host),
            (RUN | TESTS, "sdk") => {
                let service = if implementation == RUN {
                    LAUNCHER
                } else {
                    TESTER
                };
                let args = json!({ "project": args["project"],
                    "options": args["configuration"]["options"] });
                host.call_service(service, method, args, TIMEOUT)
            }
            (RUN | TESTS, "launch" | "debug" | "module") => {
                Self::start(host, implementation, method, parse(args)?)
            }
            (RUN | TESTS, "threads") => host.call_service(LAUNCHER, "threads", args, TIMEOUT),
            (RUN | TESTS, "choices") => Self::choices(host, &args),
            (TESTS, "folder") => Ok(Self::folder(host, &parse(args)?)?.unwrap_or(Value::Null)),
            (TESTS, "locate") => Self::locate(host, &args),
            (RUN | TESTS, "produce") => {
                let SourceArgs { path, text, line } = parse(args)?;
                let produce = if implementation == RUN {
                    produce_main
                } else {
                    produce_test
                };
                let made = source::of(&path, &text).and_then(|source| produce(&source, line));
                Ok(made.unwrap_or(Value::Null))
            }
            (RUN | TESTS, "places") => {
                let SourceArgs { path, text, .. } = parse(args)?;
                let found = source::of(&path, &text).map(|source| places(implementation, &source));
                Ok(json!({ "places": found.unwrap_or_default() }))
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&self, host: &Cx, topic: &str, event: Value) {
        if topic == NOTICE_DISMISSED && event["id"] == MISSING {
            self.refused.store(true, Ordering::SeqCst);
        }
        let changed = event["keys"]
            .as_array()
            .is_some_and(|keys| keys.iter().any(|key| key == OWN_SERVER));
        if topic != SETTINGS_CHANGED || !changed {
            return;
        }
        let waiting =
            std::mem::take(&mut *self.waiting.lock().unwrap_or_else(PoisonError::into_inner));
        for project in waiting {
            told(host.clear_notice_project(&project, MISSING));
            let args = json!({ "project": project, "server": SERVER });
            told(host.request("language/start", args).map(drop));
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;

#[cfg(test)]
#[path = "debugger_test.rs"]
mod debugger_tests;
