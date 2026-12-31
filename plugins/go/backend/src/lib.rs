//! The Go plugin's own code: how the IDE starts gopls, the language server, and runs, tests
//! and debugs the packages of a module (see [`run`]). gopls and Delve are the user's (see
//! [`programs`]); one that is missing is installed with `go install` when the user asks.

pub mod libraries;
pub mod programs;
mod releases;
pub mod run;
pub mod runner;
pub mod source;
pub mod wanted;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devforge_base::{Error, Result};
use devforge_native::chosen::{asked, chosen, detected};
use devforge_native::sdk::{self, REGISTRY, REGISTRY_TIMEOUT};
use devforge_process_sdk::{
    Cx, Host, NOTICE_ACTION, NOTICE_DISMISSED, PROJECT_OPENED, Plugin, SERVICE_NOTE,
    SETTINGS_CHANGED, TASK_CANCELLED, Task,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::programs::{DELVE, GOPLS, KIND, TOOLS, Tool, variable};

/// The language server's id in the manifest, and its implementation's.
const SERVER: &str = "gopls";
const SERVER_CODE: &str = "server";
/// The implementations of the run configuration types and the debug adapter.
const PROGRAM: &str = "program";
const TEST: &str = "test";
const DEBUGGER: &str = "debugger";
/// The implementation that finds the programs the settings name.
const SETTINGS: &str = "settings";
/// The implementation that provides the SDKs to the toolchains plugin.
const SDK: &str = "sdk";
/// The setting naming the user's own `go`.
const OWN_GO: &str = "go.program";
/// The button of a notice that installs a program.
const INSTALL: &str = "install";

#[derive(Debug, Default)]
struct State {
    /// The project each window shows.
    windows: BTreeMap<String, PathBuf>,
    /// The projects whose language server is wanted.
    projects: BTreeSet<PathBuf>,
    /// What is missing in each project, by the names of the programs, and not refused.
    missing: BTreeMap<PathBuf, BTreeSet<&'static str>>,
    /// The programs the user does not want installed, until the IDE starts next.
    refused: BTreeSet<&'static str>,
    /// The programs being installed.
    installing: BTreeMap<&'static str, Arc<Mutex<Child>>>,
}

#[derive(Debug, Clone, Default)]
pub struct GoPlugin {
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
    Error::new("go.io").with("reason", error.to_string())
}

/// What there is for the setting `args` asks about.
fn detect(args: &Value) -> Value {
    let key = args["key"].as_str().unwrap_or_default();
    let (name, found) = match programs::TOOLS.into_iter().find(|t| t.setting == key) {
        Some(tool) => (tool.name, programs::all_of(tool, &variable)),
        None => ("go", programs::all_go(&variable)),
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
    if own.is_null() && setting(host, OWN_GO).is_empty() {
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
    let wanted = wanted::wanted(project);
    let module = wanted
        .as_ref()
        .is_some_and(|wanted| wanted.detail.starts_with("go "));
    let own = || {
        let own = setting(host, OWN_GO);
        let default = if own.is_empty() {
            default()
        } else {
            Value::Null
        };
        let go = programs::go(&own, &variable).ok();
        devforge_native::wanted::own(&default, go, &programs::describe)
    };
    let own = own();
    if let Some(own) = own
        .as_ref()
        .filter(|own| module && wanted::gets_others(own))
    {
        return json!({ "requirements": [], "own": own });
    }
    devforge_native::wanted::answer(KIND, wanted, || own)
}

/// The project of a note of the toolchains plugin that says it uses another SDK.
fn another_sdk(event: &Value) -> Option<PathBuf> {
    let data = &event["data"];
    let project = data["project"].as_str().filter(|_| data["kind"] == KIND)?;
    Some(project.into())
}

/// What tells of the libraries a project uses.
const LIBRARIES: &str = "libraries";

/// The `go` of a project, and its `GOROOT` where the environment names another's.
struct Go {
    program: PathBuf,
    root: Option<PathBuf>,
}

/// The id of the notice that offers to install a program, and of the task that does.
fn notice_id(tool: Tool) -> String {
    format!("install-{}", tool.name)
}

fn told(outcome: Result<()>) {
    if let Err(error) = outcome {
        eprintln!("devforge-go: {error}");
    }
}

impl GoPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// The `go` for `project`: the one it uses, else the user's for all.
    fn go(host: &Host, project: &Path) -> Result<Go> {
        let own = sdk(host, project);
        if let Some(program) = sdk::program(&own, "go") {
            let root = variable("GOROOT")
                .and(own["home"].as_str())
                .map(PathBuf::from);
            return Ok(Go { program, root });
        }
        let program = programs::go(&setting(host, OWN_GO), &variable)?;
        Ok(Go {
            program,
            root: None,
        })
    }

    /// Where `tool` is; when it is not there, the windows of `project` offer to install it.
    fn tool(&self, host: &Host, project: &Path, tool: Tool) -> Result<Option<PathBuf>> {
        let found = programs::tool(tool, &setting(host, tool.setting), &variable)?;
        if found.is_none() {
            let windows = {
                let mut state = lock(&self.state);
                if state.refused.contains(tool.name) {
                    return Ok(None);
                }
                let missing = state.missing.entry(project.to_path_buf()).or_default();
                missing.insert(tool.name);
                showing(&state, project)
            };
            for window in windows {
                told(offer(host, &window, tool));
            }
        }
        Ok(found)
    }

    /// How to start gopls for the project at `root`, or that it starts later.
    fn launch_server(&self, host: &Host, root: &Path) -> Result<Value> {
        lock(&self.state).projects.insert(root.to_path_buf());
        // It asks `go` about every package.
        let go = Self::go(host, root)?;
        let Some(program) = self.tool(host, root, GOPLS)? else {
            return Ok(json!({ "waiting": true }));
        };
        let mut env = json!({});
        if let Some(path) = programs::path_with(&go.program, &variable) {
            env["PATH"] = json!(path);
        }
        if let Some(root) = go.root {
            env["GOROOT"] = json!(root);
        }
        Ok(json!({ "command": program, "env": env }))
    }

    /// How to run or debug a program or tests.
    fn start(
        &self,
        host: &Host,
        implementation: &str,
        args: RunArgs,
        debug: bool,
    ) -> Result<Value> {
        let RunArgs {
            project,
            configuration: Configuration { options },
            tests,
        } = args;
        let Go { program: go, root } = Self::go(host, &project)?;
        let own = std::env::current_exe().map_err(|e| io_error(&e))?;
        let path = programs::path_with(&go, &variable);
        let programs = run::Programs {
            go: &go,
            own: &own,
            path: path.as_deref(),
            root: root.as_deref(),
        };
        if !debug {
            return if implementation == PROGRAM {
                run::program(&project, &parse(options)?, &programs)
            } else {
                run::tests(&project, &parse(options)?, &tests, &programs)
            };
        }
        let delve = self
            .tool(host, &project, DELVE)?
            .ok_or_else(|| Error::new("go.delve-missing"))?;
        if implementation == PROGRAM {
            return run::debug_program(&project, &parse(options)?, &programs, &delve);
        }
        let find = |from: &Path, package: &str| {
            let found = runner::list(&go, from, &project, &[package]);
            found.into_iter().next().map(|(_, folder)| folder)
        };
        run::debug_tests(&project, &parse(options)?, &tests, &programs, &delve, &find)
    }

    /// Installs `tool` in a task of its own, then starts what waits for it.
    fn install(&self, host: &Host, tool: Tool) {
        for window in lock(&self.state).windows.keys() {
            told(host.clear_notice(window, &notice_id(tool)));
        }
        if lock(&self.state).installing.contains_key(tool.name) {
            return;
        }
        let (this, host) = (self.clone(), host.clone());
        let started = std::thread::Builder::new()
            .name("go-install".into())
            .spawn(move || {
                let params = json!({ "name": tool.name });
                let task = match host.start_task(&notice_id(tool), "task.install", params, true) {
                    Ok(task) => task,
                    Err(error) => return told(Err(error)),
                };
                let installed = this.run_install(&host, &task, tool);
                lock(&this.state).installing.remove(tool.name);
                match installed {
                    Ok(()) => {
                        told(task.succeed());
                        this.there(&host, tool);
                    }
                    Err(error) => told(task.fail(&error)),
                }
            });
        if let Err(error) = started {
            told(Err(io_error(&error)));
        }
    }

    fn run_install(&self, host: &Host, task: &Task, tool: Tool) -> Result<()> {
        let go = programs::go(&setting(host, OWN_GO), &variable)?;
        let mut command = Command::new(&go);
        command
            .args(["install", tool.package])
            // Not the module of a project, whose settings would be used.
            .current_dir(std::env::temp_dir());
        let ran = task
            .run(&mut command, |child| {
                lock(&self.state).installing.insert(tool.name, child);
            })
            .map_err(|e| io_error(&e))?;
        if ran.status.success() {
            return Ok(());
        }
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
        Err(Error::new("go.install-failed")
            .with("name", tool.name)
            .with("reason", last))
    }

    /// `tool` is there now: nobody is asked for it any more, and what waited for it starts.
    fn there(&self, host: &Host, tool: Tool) {
        let (windows, projects) = {
            let mut state = lock(&self.state);
            for missing in state.missing.values_mut() {
                missing.remove(tool.name);
            }
            let windows: Vec<String> = state.windows.keys().cloned().collect();
            (windows, state.projects.clone())
        };
        for window in windows {
            told(host.clear_notice(&window, &notice_id(tool)));
        }
        if tool == GOPLS {
            for project in projects {
                let args = json!({ "project": project, "server": SERVER });
                told(host.request("language/start", args).map(drop));
            }
        }
    }

    /// `window` shows `project` now, or shows it anew.
    fn opened(&self, host: &Host, window: &str, project: &Path) {
        let (changed, missing) = {
            let mut state = lock(&self.state);
            let before = state.windows.insert(window.into(), project.to_path_buf());
            let missing = state.missing.get(project).cloned().unwrap_or_default();
            (before.is_some_and(|before| before != project), missing)
        };
        for tool in TOOLS {
            if missing.contains(tool.name) {
                told(offer(host, window, tool));
            } else if changed {
                told(host.clear_notice(window, &notice_id(tool)));
            }
        }
    }

    fn refuse(&self, host: &Host, tool: Tool) {
        let windows: Vec<String> = {
            let mut state = lock(&self.state);
            state.refused.insert(tool.name);
            for missing in state.missing.values_mut() {
                missing.remove(tool.name);
            }
            state.windows.keys().cloned().collect()
        };
        for window in windows {
            told(host.clear_notice(&window, &notice_id(tool)));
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

/// Has `window` offer to install `tool`.
fn offer(host: &Host, window: &str, tool: Tool) -> Result<()> {
    host.notice(
        window,
        json!({
            "id": notice_id(tool),
            "tone": "info",
            "message": format!("missing.{}", tool.name),
            "actions": [{ "id": INSTALL, "label": "missing.install", "primary": true }],
        }),
    )
}

impl Plugin for GoPlugin {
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
            (SETTINGS, "detect") => Ok(detect(&args)),
            (LIBRARIES, "libraries") => {
                let project = Path::new(args["project"].as_str().unwrap_or_default());
                let go = Self::go(host, project)?;
                Ok(libraries::libraries(project, &go.program))
            }
            (SDK, "detect") => Ok(sdk::answer(
                KIND,
                &programs::sdks(&variable),
                &programs::describe,
            )),
            (SDK, "requirements") => Ok(requirements(host, &args)),
            (SDK, "remoteOptions" | "listRemote" | "resolve") => releases::GO
                .answer(host, method, &args)
                .unwrap_or(Ok(Value::Null)),
            (SDK, "verify") => {
                let dir = args["dir"].as_str().unwrap_or_default();
                let sdk = chosen(Path::new(dir), &["go"]).and_then(|go| programs::describe(&go));
                let sdk =
                    sdk.ok_or_else(|| Error::new("native.program-not-found").with("path", dir))?;
                Ok(json!({ "toolchain": sdk.toolchain(KIND, "") }))
            }
            (PROGRAM | TEST, "sdk") => {
                let args: RunArgs = parse(args)?;
                Self::go(host, &args.project).map(|_| Value::Null)
            }
            (PROGRAM | TEST, "launch") => self.start(host, implementation, parse(args)?, false),
            (PROGRAM | TEST, "debug") => self.start(host, implementation, parse(args)?, true),
            // Delve was started for it and listens.
            (DEBUGGER, "adapter") => {
                Ok(json!({ "host": "127.0.0.1", "port": args["arguments"]["port"] }))
            }
            (PROGRAM, "produce") => {
                let args: SourceArgs = parse(args)?;
                let made = run::produce_program(&args.project, &args.path, &args.text);
                Ok(made.unwrap_or(Value::Null))
            }
            (PROGRAM, "places") => {
                let args: SourceArgs = parse(args)?;
                Ok(json!({ "places": run::program_places(&args.path, &args.text) }))
            }
            (TEST, "produce") => {
                let args: SourceArgs = parse(args)?;
                let made = run::produce_test(&args.project, &args.path, &args.text, args.line);
                Ok(made.unwrap_or(Value::Null))
            }
            (TEST, "places") => {
                let args: SourceArgs = parse(args)?;
                Ok(json!({ "places": run::test_places(&args.path, &args.text) }))
            }
            (TEST, "folder") => Ok(run::produce_folder(&parse(args)?).unwrap_or(Value::Null)),
            (TEST, "locate") => run::locate(&args["location"]),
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
        let about = |key: &str| {
            let id = text(key);
            TOOLS.into_iter().find(|tool| notice_id(*tool) == id)
        };
        match topic {
            PROJECT_OPENED => self.opened(cx, text("window"), Path::new(text("project"))),
            NOTICE_ACTION if text("action") == INSTALL => {
                if let Some(tool) = about("id") {
                    self.install(cx, tool);
                }
            }
            NOTICE_DISMISSED => {
                if let Some(tool) = about("id") {
                    self.refuse(cx, tool);
                }
            }
            TASK_CANCELLED => {
                let running = about("key")
                    .and_then(|tool| lock(&self.state).installing.get(tool.name).cloned());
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
                if changed(OWN_GO) || changed(GOPLS.setting) {
                    self.there(cx, GOPLS);
                }
                if changed(DELVE.setting) {
                    self.there(cx, DELVE);
                }
            }
            _ => {}
        }
    }
}
