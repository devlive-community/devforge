//! The Rust plugin's own code: how the IDE starts rust-analyzer, the language server, and runs,
//! tests and debugs with Cargo (see [`run`]). All are the user's; rust-analyzer is added with
//! rustup when it is missing and the user asks.

pub mod libraries;
pub mod package;
mod releases;
pub mod run;
pub mod runner;
pub mod sdks;
pub mod source;
pub mod wanted;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devforge_base::{Error, Result};
use devforge_native::chosen::{asked, chosen, detected};
use devforge_native::lldb;
use devforge_native::programs::{self, variable};
use devforge_native::sdk::{self, REGISTRY, REGISTRY_TIMEOUT};
use devforge_process_sdk::{
    Cx, Host, NOTICE_ACTION, NOTICE_DISMISSED, PROJECT_OPENED, Plugin, SERVICE_NOTE,
    SETTINGS_CHANGED, TASK_CANCELLED, Task,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::sdks::KIND;

/// The language server's id in the manifest, which is its program's name too, and its
/// implementation's.
const SERVER: &str = "rust-analyzer";
const SERVER_CODE: &str = "server";
/// The implementations of the run configuration types and the debug adapter.
const PROGRAM: &str = "program";
const TEST: &str = "test";
const DEBUGGER: &str = "debugger";
/// The settings that name the user's own programs.
const OWN_CARGO: &str = "rust.cargo";
const OWN_SERVER: &str = "rust.analyzer";
const OWN_LLDB: &str = "rust.lldb";
/// The implementation that finds the programs the settings name.
const SETTINGS: &str = "settings";
/// The implementation that provides the toolchains to the toolchains plugin.
const SDK: &str = "sdk";
/// The notice that offers rust-analyzer, and the task that adds it.
const OFFER: &str = "install-rust-analyzer";
/// The button of the notice.
const INSTALL: &str = "install";

#[derive(Debug, Default)]
struct State {
    /// The project each window shows.
    windows: BTreeMap<String, PathBuf>,
    /// The projects whose language server is wanted.
    projects: BTreeSet<PathBuf>,
    /// Those of them that wait for it to be installed.
    missing: BTreeSet<PathBuf>,
    /// Whether the user does not want it installed, until the IDE starts next.
    refused: bool,
    /// The installation that runs.
    installing: Option<Arc<Mutex<Child>>>,
}

#[derive(Debug, Clone, Default)]
pub struct RustPlugin {
    state: Arc<Mutex<State>>,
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
    project: PathBuf,
    path: PathBuf,
    text: String,
    #[serde(default)]
    line: usize,
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

fn setting(host: &Host, key: &str) -> String {
    let value = host.setting(key).ok().flatten();
    let text = value.as_ref().and_then(Value::as_str);
    text.unwrap_or_default().trim().to_string()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn io_error(error: &std::io::Error) -> Error {
    Error::new("native.io").with("reason", error.to_string())
}

fn told(outcome: Result<()>) {
    if let Err(error) = outcome {
        eprintln!("devforge-rust: {error}");
    }
}

/// What tells of the libraries a project uses.
const LIBRARIES: &str = "libraries";

/// Cargo's own folder, with what it downloaded.
fn cargo_home() -> Option<PathBuf> {
    let own = variable("CARGO_HOME").map(PathBuf::from);
    own.or_else(|| Some(programs::home(&variable)?.join(".cargo")))
}

/// Where rustup puts programs, and Homebrew.
fn folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = cargo_home()
        .map(|own| own.join("bin"))
        .into_iter()
        .collect();
    if !cfg!(windows) {
        folders.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    }
    folders
}

/// Whether `program` is there for the toolchain of the project at `root`: that of rustup only
/// passes on, and may have nothing to pass on to.
fn works(program: &Path, root: &Path) -> bool {
    let status = Command::new(program)
        .arg("--version")
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    status.is_ok_and(|status| status.success())
}

/// What there is for the setting `args` asks about.
fn detect(args: &Value) -> Value {
    let (name, found) = match args["key"].as_str().unwrap_or_default() {
        OWN_CARGO => ("cargo", programs::all("cargo", &folders(), &variable)),
        OWN_SERVER => {
            let root = args["project"].as_str().map(PathBuf::from);
            let root = root.unwrap_or_else(std::env::temp_dir);
            let mut found = programs::all(SERVER, &folders(), &variable);
            found.retain(|program| works(program, &root));
            (SERVER, found)
        }
        _ => ("lldb-dap", lldb::all(&variable)),
    };
    detected(&found, asked(args).and_then(|path| chosen(&path, &[name])))
}

/// The SDK the project at `project` uses, as the toolchains plugin says: its own, else the
/// default, unless the settings name one; null for none.
fn sdk(host: &Host, project: &Path) -> Value {
    let ask = |method: &str, args: Value| {
        host.call_service(REGISTRY, method, args, REGISTRY_TIMEOUT)
            .unwrap_or_default()
    };
    let own = ask("bound", json!({ "project": project, "kind": KIND }));
    if own.is_null() && setting(host, OWN_CARGO).is_empty() {
        return ask("default", json!({ "kind": KIND }));
    }
    own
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
        let own = setting(host, OWN_CARGO);
        let default = if own.is_empty() {
            default()
        } else {
            Value::Null
        };
        let version = default["version"].as_str().map(String::from);
        version.or_else(|| {
            let cargo = RustPlugin::cargo(host, &Value::Null).ok()?;
            sdk::version(&sdk::ask(&cargo, &["--version"])?)
        })
    })
}

/// The project of a note of the toolchains plugin that says it uses another SDK.
fn another_sdk(event: &Value) -> Option<PathBuf> {
    let data = &event["data"];
    let project = data["project"].as_str().filter(|_| data["kind"] == KIND)?;
    Some(project.into())
}

impl RustPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// The Cargo of a project that uses `own`, else the user's for all.
    fn cargo(host: &Host, own: &Value) -> Result<PathBuf> {
        if let Some(cargo) = sdk::program(own, "cargo") {
            return Ok(cargo);
        }
        programs::find("cargo", &setting(host, OWN_CARGO), &folders(), &variable)?
            .ok_or_else(|| Error::new("rust.missing"))
    }

    fn server(host: &Host, root: &Path, sdk: &Value) -> Result<Option<PathBuf>> {
        if let Some(own) = programs::own(SERVER, &setting(host, OWN_SERVER))? {
            return Ok(Some(own));
        }
        if let Some(own) = sdk::program(sdk, SERVER) {
            return Ok(Some(own));
        }
        let all = programs::all(SERVER, &folders(), &variable);
        Ok(all.into_iter().find(|program| works(program, root)))
    }

    /// How to start rust-analyzer for the project at `root`, or that it starts later.
    fn launch_server(&self, host: &Host, root: &Path) -> Result<Value> {
        lock(&self.state).projects.insert(root.to_path_buf());
        // It asks Cargo about every package.
        let own = sdk(host, root);
        let cargo = Self::cargo(host, &own)?;
        let Some(program) = Self::server(host, root, &own)? else {
            let windows = {
                let mut state = lock(&self.state);
                state.missing.insert(root.to_path_buf());
                if state.refused {
                    Vec::new()
                } else {
                    showing(&state, root)
                }
            };
            for window in windows {
                told(offer(host, &window));
            }
            return Ok(json!({ "waiting": true }));
        };
        let mut env = json!({});
        if let Some(path) = programs::path_with(&cargo, &variable) {
            env["PATH"] = json!(path);
        }
        // It looks for these where rustup puts its own before it looks on the `PATH`.
        for (variable, name) in [("CARGO", "cargo"), ("RUSTC", "rustc")] {
            if let Some(program) = sdk::program(&own, name) {
                env[variable] = json!(program);
            }
        }
        Ok(json!({ "command": program, "env": env }))
    }

    /// How to run or debug a program or tests.
    fn start(host: &Host, implementation: &str, args: RunArgs, debug: bool) -> Result<Value> {
        let RunArgs {
            project,
            configuration: Configuration { options },
            tests,
        } = args;
        let cargo = Self::cargo(host, &sdk(host, &project))?;
        let own = std::env::current_exe().map_err(|e| io_error(&e))?;
        let path = programs::path_with(&cargo, &variable);
        let programs = run::Programs {
            cargo: &cargo,
            own: &own,
            path: path.as_deref(),
        };
        let lldb = || lldb::find(&setting(host, OWN_LLDB), &variable);
        match (implementation == PROGRAM, debug) {
            (true, false) => run::program(&project, &parse(options)?, &programs),
            (true, true) => run::debug_program(&project, &parse(options)?, &programs, lldb()?),
            (false, false) => run::tests(&project, &parse(options)?, &tests, &programs),
            (false, true) => {
                run::debug_tests(&project, &parse(options)?, &tests, &programs, lldb()?)
            }
        }
    }

    /// Adds rust-analyzer in a task of its own, then starts what waits for it.
    fn install(&self, host: &Host) {
        self.clear(host);
        if lock(&self.state).installing.is_some() {
            return;
        }
        let (this, host) = (self.clone(), host.clone());
        let started = std::thread::Builder::new()
            .name("rustup".into())
            .spawn(move || {
                let task = match host.start_task(OFFER, "task.install", json!({}), true) {
                    Ok(task) => task,
                    Err(error) => return told(Err(error)),
                };
                let missing = lock(&this.state).missing.clone();
                let installed = missing
                    .iter()
                    .try_for_each(|project| this.run_install(&host, &task, project));
                lock(&this.state).installing = None;
                match installed {
                    Ok(()) => {
                        told(task.succeed());
                        this.there(&host);
                    }
                    Err(error) => told(task.fail(&error)),
                }
            });
        if let Err(error) = started {
            told(Err(io_error(&error)));
        }
    }

    /// Adds it to the toolchain of `project`, which may ask for one of its own.
    fn run_install(&self, host: &Host, task: &Task, project: &Path) -> Result<()> {
        let rustup = programs::find("rustup", "", &folders(), &variable)?
            .ok_or_else(|| Error::new("rust.rustup-missing"))?;
        let own = sdk(host, project);
        let named = own["home"].as_str();
        let named = named.and_then(|home| sdks::name(Path::new(home), &variable));
        let mut command = Command::new(rustup);
        command
            .args(["component", "add", SERVER])
            .args(named.iter().flat_map(|name| ["--toolchain", name]))
            .current_dir(project);
        let ran = task
            .run(&mut command, |child| {
                lock(&self.state).installing = Some(child);
            })
            .map_err(|e| io_error(&e))?;
        if ran.status.code().is_none() {
            return Err(Error::cancelled());
        }
        let last = ran
            .said
            .trim()
            .lines()
            .last()
            .unwrap_or_default()
            .to_string();
        if !ran.status.success() {
            return Err(Error::new("rust.install-failed").with("reason", last));
        }
        // Another toolchain may have been meant than the one it was added to.
        match Self::server(host, project, &own)? {
            Some(_) => Ok(()),
            None => Err(Error::new("rust.install-elsewhere")),
        }
    }

    fn clear(&self, host: &Host) {
        let windows: Vec<String> = lock(&self.state).windows.keys().cloned().collect();
        for window in windows {
            told(host.clear_notice(&window, OFFER));
        }
    }

    /// The server is there, or another one: what waited for it starts.
    fn there(&self, host: &Host) {
        self.clear(host);
        let projects = {
            let mut state = lock(&self.state);
            state.missing.clear();
            state.projects.clone()
        };
        for project in projects {
            let args = json!({ "project": project, "server": SERVER });
            told(host.request("language/start", args).map(drop));
        }
    }

    /// `window` shows `project` now, or shows it anew.
    fn opened(&self, host: &Host, window: &str, project: &Path) {
        let (changed, missing) = {
            let mut state = lock(&self.state);
            let before = state.windows.insert(window.into(), project.to_path_buf());
            let missing = !state.refused && state.missing.contains(project);
            (before.is_some_and(|before| before != project), missing)
        };
        if missing {
            told(offer(host, window));
        } else if changed {
            told(host.clear_notice(window, OFFER));
        }
    }
}

/// The windows that show `project`.
fn showing(state: &State, project: &Path) -> Vec<String> {
    state
        .windows
        .iter()
        .filter(|(_, shown)| shown.as_path() == project)
        .map(|(window, _)| window.clone())
        .collect()
}

/// Has `window` offer to add rust-analyzer.
fn offer(host: &Host, window: &str) -> Result<()> {
    host.notice(
        window,
        json!({
            "id": OFFER,
            "tone": "info",
            "message": "missing.analyzer",
            "actions": [{ "id": INSTALL, "label": "missing.install", "primary": true }],
        }),
    )
}

impl Plugin for RustPlugin {
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            (SERVER_CODE, "launch") => {
                let project = args["project"].as_str().unwrap_or_default();
                self.launch_server(host, Path::new(project))
            }
            (PROGRAM | TEST, "sdk") => {
                let args: RunArgs = parse(args)?;
                Self::cargo(host, &sdk(host, &args.project)).map(|_| Value::Null)
            }
            (PROGRAM | TEST, "launch") => Self::start(host, implementation, parse(args)?, false),
            (PROGRAM | TEST, "debug") => Self::start(host, implementation, parse(args)?, true),
            (SETTINGS, "detect") => Ok(detect(&args)),
            (LIBRARIES, "libraries") => {
                let project = Path::new(args["project"].as_str().unwrap_or_default());
                let rustc = Self::cargo(host, &sdk(host, project)).ok().map(|cargo| {
                    cargo.with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX))
                });
                let home = cargo_home();
                Ok(libraries::libraries(
                    project,
                    home.as_deref(),
                    rustc.as_deref(),
                ))
            }
            (SDK, "detect") => Ok(sdk::answer(KIND, &sdks::all(&variable), &sdks::describe)),
            (SDK, "requirements") => Ok(requirements(host, &args)),
            (SDK, "remoteOptions" | "listRemote" | "resolve") => releases::RUST
                .answer(host, method, &args)
                .unwrap_or(Ok(Value::Null)),
            (SDK, "verify") => {
                releases::assemble(Path::new(args["dir"].as_str().unwrap_or_default()))?;
                let dir = args["dir"].as_str().unwrap_or_default();
                let sdk =
                    chosen(Path::new(dir), &["rustc"]).and_then(|rustc| sdks::describe(&rustc));
                let sdk =
                    sdk.ok_or_else(|| Error::new("native.program-not-found").with("path", dir))?;
                Ok(json!({ "toolchain": sdk.toolchain(KIND, "") }))
            }
            (DEBUGGER, "adapter") => Ok(lldb::reached(&args["arguments"])),
            (TEST, "folder") => Ok(run::produce_folder(&parse(args)?).unwrap_or(Value::Null)),
            (TEST, "locate") => run::locate(&args["location"]),
            (PROGRAM | TEST, "produce" | "places") => {
                let SourceArgs {
                    project,
                    path,
                    text,
                    line,
                } = parse(args)?;
                Ok(match (implementation, method) {
                    (PROGRAM, "produce") => json!(run::produce_program(&project, &path, &text)),
                    (PROGRAM, _) => {
                        json!({ "places": run::program_places(&project, &path, &text) })
                    }
                    (_, "produce") => json!(run::produce_test(&project, &path, &text, line)),
                    _ => json!({ "places": run::test_places(&project, &path, &text) }),
                })
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        if topic == SERVICE_NOTE && event["data"]["kind"] == KIND {
            cx.libraries_changed(event["data"]["project"].as_str());
        }
        let text = |key: &str| event.get(key).and_then(Value::as_str).unwrap_or_default();
        match topic {
            PROJECT_OPENED => self.opened(cx, text("window"), Path::new(text("project"))),
            NOTICE_ACTION if text("id") == OFFER && text("action") == INSTALL => self.install(cx),
            NOTICE_DISMISSED if text("id") == OFFER => {
                lock(&self.state).refused = true;
                self.clear(cx);
            }
            TASK_CANCELLED if text("key") == OFFER => {
                let running = lock(&self.state).installing.clone();
                if let Some(child) = running {
                    let _ = lock(&child).kill();
                }
            }
            SERVICE_NOTE => {
                let project = another_sdk(&event);
                if let Some(project) =
                    project.filter(|project| lock(&self.state).projects.contains(project))
                {
                    let args = json!({ "project": project, "server": SERVER });
                    told(cx.request("language/start", args).map(drop));
                }
            }
            SETTINGS_CHANGED => {
                let keys = event["keys"].as_array();
                let changed =
                    |setting: &str| keys.is_some_and(|keys| keys.iter().any(|key| key == setting));
                if changed(OWN_CARGO) || changed(OWN_SERVER) {
                    self.there(cx);
                }
            }
            _ => {}
        }
    }
}
