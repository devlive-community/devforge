//! The Ruby plugin's own code: what the editor shows of a file and completes in it (see [`read`];
//! what Ruby itself brings the interpreter tells, see [`builtin`]), what Ruby says is wrong
//! ([`check`]), and how files and tests are run ([`run`]). A language server the user has is
//! started too, and is asked before the plugin itself.

pub mod builtin;
pub mod check;
pub mod debugging;
pub mod lex;
pub mod libraries;
pub mod programs;
pub mod read;
pub mod run;
mod server;
pub mod wanted;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devforge_base::{Error, Result};
use devforge_classes::dynamic::Names;
use devforge_classes::{File, World, structure};
use devforge_fetched::{Managed, Servers};
use devforge_native::chosen::{asked, chosen, detected, on_path};
use devforge_native::sdk::{self, REGISTRY, REGISTRY_TIMEOUT};
use devforge_process_sdk::project_files::ProjectFiles;
use devforge_process_sdk::{Cx, Host, Plugin, SERVICE_NOTE, SETTINGS_CHANGED};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::builtin::Builtins;
use crate::programs::KIND;

/// The language server's id in the manifest.
const SERVER: &str = "ruby";
/// The settings naming the user's own programs.
const OWN_RUBY: &str = "ruby.interpreter";
const OWN_SERVER: &str = "ruby.server";
/// The implementation of the debug adapter.
const DEBUGGER: &str = "debugger";

#[derive(Debug)]
struct State {
    files: ProjectFiles<File>,
    builtins: Builtins,
    /// The language server, got when there is none.
    servers: Servers,
    /// The Ruby each project uses, until something changes.
    used: Mutex<HashMap<PathBuf, PathBuf>>,
}

#[derive(Debug, Clone)]
pub struct RubyPlugin(Arc<State>);

fn is_ruby(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [".rb", ".rake", ".gemspec", ".ru"]
        .iter()
        .any(|ending| name.ends_with(ending))
        || matches!(name.as_str(), "rakefile" | "gemfile")
}

impl Default for RubyPlugin {
    fn default() -> Self {
        Self(Arc::new(State {
            files: ProjectFiles::new(is_ruby, read::read),
            builtins: Builtins::default(),
            servers: Servers::new(SERVER, "missing.server"),
            used: Mutex::default(),
        }))
    }
}

#[derive(Debug, Deserialize)]
struct CodeArgs {
    #[serde(default)]
    path: PathBuf,
    text: String,
    #[serde(default)]
    offset: usize,
}

#[derive(Debug, Deserialize)]
struct RunArgs {
    project: PathBuf,
    configuration: Configuration,
    #[serde(default)]
    tests: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Configuration {
    options: Value,
}

#[derive(Debug, Deserialize)]
struct SourceArgs {
    #[serde(default)]
    project: PathBuf,
    path: PathBuf,
    #[serde(default)]
    text: String,
    #[serde(default)]
    line: usize,
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn setting(host: &Host, key: &str) -> String {
    let value = host.setting(key).ok().flatten();
    let text = value.as_ref().and_then(Value::as_str);
    text.unwrap_or_default().trim().to_string()
}

/// What the project of `args` asks for that it does not get by itself.
fn requirements(host: &Host, args: &Value) -> Value {
    let project = Path::new(args["project"].as_str().unwrap_or_default());
    let default = || {
        host.call_service(
            REGISTRY,
            "default",
            json!({ "kind": KIND }),
            REGISTRY_TIMEOUT,
        )
        .unwrap_or_default()
    };
    devforge_native::wanted::answer(KIND, wanted::wanted(project), || {
        let own = setting(host, OWN_RUBY);
        let default = if own.is_empty() {
            default()
        } else {
            Value::Null
        };
        devforge_native::wanted::own(&default, programs::ruby(&own).ok(), &programs::describe)
    })
}

/// The Ruby the project at `project` uses: its own, else the one in the settings, else the
/// default, else the first there is.
fn ruby(host: &Host, project: &Path) -> Result<PathBuf> {
    let ask = |method: &str, args: Value| {
        host.call_service(REGISTRY, method, args, REGISTRY_TIMEOUT)
            .unwrap_or_default()
    };
    let bound = ask("bound", json!({ "project": project, "kind": KIND }));
    if let Some(program) = sdk::program(&bound, programs::RUBY) {
        return Ok(program);
    }
    let own = setting(host, OWN_RUBY);
    if own.is_empty()
        && let Some(program) =
            sdk::program(&ask("default", json!({ "kind": KIND })), programs::RUBY)
    {
        return Ok(program);
    }
    programs::ruby(&own)
}

/// What there is for the setting `args` asks about.
fn detect(args: &Value) -> Value {
    if args["key"] == OWN_SERVER {
        let names: Vec<&str> = programs::SERVERS.iter().map(|(name, _)| *name).collect();
        let mut found = on_path(&names);
        found.extend(server::any(&data()));
        let mut answer = detected(&found, asked(args).and_then(|path| chosen(&path, &names)));
        // Without one it is got once the user agrees.
        answer["downloads"] = json!(true);
        return answer;
    }
    let found: Vec<PathBuf> = programs::all().into_iter().map(|(_, ruby)| ruby).collect();
    detected(
        &found,
        asked(args).and_then(|path| chosen(&path, &[programs::RUBY])),
    )
}

/// The makers of Ruby have no build to download: the package manager of the system installs it.
const PACKAGES: Managed = Managed {
    brew: &["ruby", "ruby@3.4", "ruby@3.3"],
    brew_with: &[],
    winget: &[
        ("RubyInstallerTeam.RubyWithDevKit.3.4", "3.4"),
        ("RubyInstallerTeam.RubyWithDevKit.3.3", "3.3"),
    ],
    apt: &["ruby-full", "build-essential"],
    dnf: &["ruby", "ruby-devel"],
    pacman: &["ruby"],
};

/// The folder the IDE gave the plugin for its files.
fn data() -> PathBuf {
    let data = std::env::var_os("DEVFORGE_PLUGIN_DATA").map(PathBuf::from);
    data.unwrap_or_else(std::env::temp_dir)
}

impl RubyPlugin {
    /// The Ruby `project` uses, asked for once.
    fn used(&self, host: &Host, project: &Path) -> Option<PathBuf> {
        if let Some(ruby) = lock(&self.0.used).get(project) {
            return Some(ruby.clone());
        }
        let found = ruby(host, project).ok()?;
        lock(&self.0.used).insert(project.to_path_buf(), found.clone());
        Some(found)
    }

    fn world(&self, cx: &Cx, path: &Path, text: &str) -> World {
        let files = &self.0.files;
        let root = files.root(cx, path);
        let unsaved = files.unsaved(cx, path);
        let mut all = files.all(root.as_deref(), path, text, &unsaved);
        let ruby = self.used(cx, root.as_deref().unwrap_or(path));
        all.extend(ruby.and_then(|ruby| self.0.builtins.of(&ruby)));
        World::new(all)
    }

    fn launch_server(&self, host: &Host, project: &Path) -> Result<Value> {
        self.0.servers.used(project);
        let program = ruby(host, project).ok();
        let own = setting(host, OWN_SERVER);
        if let Some((server, args)) = programs::server(&own, program.as_deref())? {
            return Ok(json!({ "command": server, "args": args }));
        }
        // The plugin itself answers until there is one. The one to download runs on Ruby.
        let place = |program: &PathBuf| server::folder(&data(), program);
        let Some((program, folder)) = program.and_then(|p| place(&p).map(|folder| (p, folder)))
        else {
            return Ok(json!({ "missing": "missing.ruby" }));
        };
        if let Some(launch) = server::launch(&folder, &program) {
            return Ok(launch);
        }
        self.0.servers.launch(host, project, move |host, wanted| {
            server::install(host, &folder, &program, wanted)
        })
    }
}

impl Plugin for RubyPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("code", "analyze") => {
                let CodeArgs { path, text, .. } = parse(args)?;
                Ok(structure::analyze(&read::read(&path, &text)))
            }
            ("code", "completion" | "definition" | "hover") => {
                let CodeArgs { path, text, offset } = parse(args)?;
                let world = self.world(cx, &path, &text);
                let names = Names {
                    world: &world,
                    type_of: read::type_of,
                };
                Ok(match method {
                    "completion" => names.complete(offset),
                    "definition" => names.definition(offset),
                    _ => names.hover(offset),
                })
            }
            ("check", "check") => {
                let SourceArgs { path, .. } = parse(args)?;
                let root = self.0.files.root(cx, &path);
                let ruby = self.used(cx, root.as_deref().unwrap_or(&path));
                Ok(ruby.map_or(Value::Null, |ruby| check::check(&ruby, &path)))
            }
            ("server", "launch") => {
                let project = args["project"].as_str().unwrap_or_default();
                self.launch_server(cx, Path::new(project))
            }
            ("settings", "detect") => Ok(detect(&args)),
            ("libraries", "libraries") => {
                let project = Path::new(args["project"].as_str().unwrap_or_default());
                Ok(libraries::libraries(project, &ruby(cx, project)?))
            }
            ("sdk", "detect") => Ok(sdk::answer(KIND, &programs::all(), &programs::describe)),
            ("sdk", "remoteOptions" | "listRemote" | "resolve") => {
                PACKAGES.answer(method, &args).unwrap_or(Ok(Value::Null))
            }
            ("sdk", "requirements") => Ok(requirements(cx, &args)),
            ("sdk", "verify") => {
                let dir = args["dir"].as_str().unwrap_or_default();
                let sdk = chosen(Path::new(dir), &[programs::RUBY])
                    .and_then(|ruby| programs::describe(&ruby))
                    .ok_or_else(|| Error::new("native.program-not-found").with("path", dir))?;
                Ok(json!({ "toolchain": sdk.toolchain(KIND, "") }))
            }
            ("script" | "test", "sdk") => {
                let args: RunArgs = parse(args)?;
                ruby(cx, &args.project).map(|_| Value::Null)
            }
            (DEBUGGER, "adapter") => debugging::adapter(),
            ("script" | "test", "launch" | "debug") => {
                let RunArgs {
                    project,
                    configuration: Configuration { options },
                    tests,
                } = parse(args)?;
                let ruby = ruby(cx, &project)?;
                let data = std::env::var_os("DEVFORGE_PLUGIN_DATA").map(PathBuf::from);
                let data = data.unwrap_or_else(std::env::temp_dir);
                let launch = match implementation {
                    "script" => run::script(&project, &parse(options)?, &ruby),
                    _ => run::tests(&project, &parse(options)?, &tests, &ruby, &data),
                }?;
                match method {
                    "debug" => debugging::answer(launch, &data),
                    _ => Ok(launch),
                }
            }
            ("script" | "test", "places") => {
                let SourceArgs { path, text, .. } = parse(args)?;
                let places = match implementation {
                    "script" => run::script_places(&path, &text),
                    _ => run::test_places(&path, &text),
                };
                Ok(json!({ "places": places }))
            }
            ("script" | "test", "produce") => {
                let SourceArgs {
                    project,
                    path,
                    text,
                    line,
                } = parse(args)?;
                let made = match implementation {
                    "script" => run::produce_script(&project, &path, &text),
                    _ => run::produce_test(&project, &path, &text, line),
                };
                Ok(made.unwrap_or(Value::Null))
            }
            ("test", "folder") => Ok(run::produce_folder(&parse(args)?).unwrap_or(Value::Null)),
            ("test", "locate") => run::locate(&args["location"]),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        if topic == SERVICE_NOTE && event["data"]["kind"] == KIND {
            cx.libraries_changed(event["data"]["project"].as_str());
        }
        if self.0.servers.event(cx, topic, &event, server::NAME) {
            return;
        }
        if topic == SERVICE_NOTE && event["data"]["kind"] == KIND {
            lock(&self.0.used).clear();
        }
        if topic == SETTINGS_CHANGED {
            let keys = event["keys"].as_array();
            let changed = |own: &str| keys.is_some_and(|keys| keys.iter().any(|key| key == own));
            if changed(OWN_RUBY) {
                lock(&self.0.used).clear();
            }
            if changed(OWN_SERVER) {
                self.0.servers.restart(cx);
            }
        }
    }
}
