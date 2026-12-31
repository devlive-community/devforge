//! The Python plugin's own code: how the IDE starts Pyright, the language server (see
//! [`server`]), and runs (see [`run`]), tests (see [`testing`]) and debugs Python with the
//! interpreter of the project (see [`interpreter`]). What is not on the computer is downloaded
//! (see [`tools`]).

pub mod interpreter;
pub mod libraries;
mod releases;
pub mod run;
pub mod server;
pub mod source;
pub mod testing;
pub mod tools;
pub mod wanted;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devforge_base::{Error, Result};
use devforge_native::chosen::{asked, chosen, detected, on_path as on_the_path};
use devforge_native::programs::variable;
use devforge_native::sdk::{self, REGISTRY, REGISTRY_TIMEOUT};
use devforge_process_sdk::{
    Cx, DownloadRequest, Host, Plugin, SERVICE_NOTE, SETTINGS_CHANGED, TASK_RETRY,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::interpreter::{Installed, on_path};
use crate::tools::{DEBUGPY, PYRIGHT, Package};
use devforge_pythons::{self as sdks, KIND};

/// The language server's id in the manifest, and its implementation's.
const SERVER: &str = "pyright";
const SERVER_CODE: &str = "server";
/// The implementations of the run configuration types and the debug adapter.
const SCRIPT: &str = "script";
const TEST: &str = "test";
const DEBUGGER: &str = "debugger";
/// The implementation that finds the programs the settings name.
const SETTINGS: &str = "settings";
/// The implementation that provides the interpreters to the toolchains plugin.
const SDK: &str = "sdk";
/// The settings naming the user's own programs.
const OWN_SERVER: &str = "python.server";
const OWN_INTERPRETER: &str = "python.interpreter";

#[derive(Debug, Default)]
struct State {
    /// The projects whose server was asked for.
    projects: BTreeSet<PathBuf>,
    /// Those whose server starts once Pyright is there.
    waiting: BTreeSet<PathBuf>,
    preparing: bool,
    /// Why Pyright could not be had, told to each project that waited, once.
    failed: Option<(Error, BTreeSet<PathBuf>)>,
}

#[derive(Debug, Clone, Default)]
pub struct PythonPlugin {
    data: Option<PathBuf>,
    state: Arc<Mutex<State>>,
    /// Held while debugpy is downloaded, so that it is only once.
    fetching: Arc<Mutex<()>>,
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

fn text_setting(host: &Host, key: &str) -> String {
    let value = host.setting(key).ok().flatten();
    let text = value.as_ref().and_then(Value::as_str);
    text.unwrap_or_default().trim().to_string()
}

/// What tells of the libraries a project uses.
const LIBRARIES: &str = "libraries";

/// The SDK the project at `project` uses, as the toolchains plugin says; null for none.
fn sdk(host: &Host, project: &Path) -> Value {
    let args = json!({ "project": project, "kind": KIND });
    host.call_service(REGISTRY, "bound", args, REGISTRY_TIMEOUT)
        .unwrap_or_default()
}

/// What the project of `args` asks for that it does not get by itself.
fn requirements(host: &Host, args: &Value) -> Value {
    let project = Path::new(args["project"].as_str().unwrap_or_default());
    // Its environment was made with the one it is for.
    if let Some(python) = interpreter::environment(project, project) {
        let own = sdks::describe(&python).map(|sdk| sdk.version);
        return json!({ "requirements": [], "own": own });
    }
    devforge_native::wanted::answer(KIND, wanted::wanted(project), || {
        let own = text_setting(host, OWN_INTERPRETER);
        let python = interpreter::choose(project, project, &own, &finder(host)).ok();
        devforge_native::wanted::own(&Value::Null, python, &sdks::describe)
    })
}

/// The project of a note of the toolchains plugin that says it uses another SDK.
fn another_sdk(event: &Value) -> Option<PathBuf> {
    let data = &event["data"];
    let project = data["project"].as_str().filter(|_| data["kind"] == KIND)?;
    Some(project.into())
}

/// The interpreter the user chose for `project`, else for all; empty for neither.
///
/// What finds others is [`finder`].
fn interpreter_of(host: &Host, project: &Path) -> String {
    match sdk::program(&sdk(host, project), "python") {
        Some(program) => program.display().to_string(),
        None => text_setting(host, OWN_INTERPRETER),
    }
}

/// Finds the interpreter of a project without its own or an environment: the default one, else
/// that on the `PATH`.
fn finder(host: &Host) -> impl Fn(&str) -> Option<PathBuf> {
    let args = json!({ "kind": KIND });
    let default = host
        .call_service(REGISTRY, "default", args, REGISTRY_TIMEOUT)
        .unwrap_or_default();
    let default = sdk::program(&default, "python");
    move |name| match &default {
        Some(default) if interpreter::NAMES.contains(&name) => Some(default.clone()),
        _ => on_path(name),
    }
}

impl PythonPlugin {
    /// The plugin with the data folder the IDE gave its process.
    pub fn new() -> Self {
        Self {
            data: std::env::var_os("DEVFORGE_PLUGIN_DATA").map(PathBuf::from),
            ..Self::default()
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The folder the IDE gave the plugin for its files.
    fn data(&self) -> Result<&Path> {
        self.data
            .as_deref()
            .ok_or_else(|| Error::new("python.io").with("reason", "no data folder"))
    }

    /// How to start the language server for the project at `root`, or that it starts later.
    fn launch_server(&self, host: &Host, root: &Path) -> Result<Value> {
        self.lock().projects.insert(root.to_path_buf());
        let own = text_setting(host, OWN_SERVER);
        if let Some(mut answer) = server::launch(&own, self.data()?, &on_path)? {
            let interpreter = interpreter_of(host, root);
            answer["settings"] = server::settings(root, &interpreter, &finder(host));
            return Ok(answer);
        }
        let mut state = self.lock();
        if let Some((error, projects)) = &mut state.failed
            && projects.remove(root)
        {
            return Err(error.clone());
        }
        state.waiting.insert(root.to_path_buf());
        if !state.preparing {
            let (this, host) = (self.clone(), host.clone());
            std::thread::Builder::new()
                .name("pyright-prepare".into())
                .spawn(move || this.prepare_server(&host))
                .map_err(|e| tools::io_error(&e))?;
            state.preparing = true;
        }
        Ok(json!({ "waiting": true }))
    }

    /// Downloads Pyright, then starts the servers that wait for it.
    fn prepare_server(&self, host: &Host) {
        let outcome = self.fetch(host, PYRIGHT, false);
        let waiting = {
            let mut state = self.lock();
            state.preparing = false;
            let waiting = std::mem::take(&mut state.waiting);
            state.failed = outcome.err().map(|error| (error, waiting.clone()));
            waiting
        };
        // Each asks again how to start it, and now hears how, or why it cannot be.
        start_servers(host, waiting);
    }

    /// Downloads `package` as a task the user sees.
    fn fetch(&self, host: &Host, package: Package, wanted: bool) -> Result<PathBuf> {
        let params = json!({ "name": package.name });
        let task = host.start_retryable_task(package.name, "task.prepare", params, true)?;
        let fetched = || -> Result<PathBuf> {
            let data = self.data()?;
            task.progress(None, Some("task.prepare.download"))?;
            let done = host.download(&DownloadRequest {
                url: package.url.into(),
                path: format!("downloads/{}", package.file()),
                checksum: Some(package.checksum()),
                task: Some(package.name.into()),
                component: Some(package.component(wanted)),
                ..DownloadRequest::default()
            })?;
            task.progress(None, Some("task.prepare.unpack"))?;
            let file = Path::new(&done.path);
            let unpacked = package.unpack(file, data);
            let _ = std::fs::remove_file(file);
            unpacked?;
            package
                .installed(data)
                .ok_or_else(|| Error::new("python.download-broken").with("reason", package.name))
        };
        let fetched = fetched();
        let _ = match &fetched {
            Ok(_) => task.succeed(),
            Err(error) => task.fail(error),
        };
        fetched
    }

    /// The folder of a debugpy: the interpreter's own, else a downloaded one.
    fn debugpy(&self, host: &Host, has: &Installed) -> Result<PathBuf> {
        if has.version < (3, 8) {
            let version = format!("{}.{}", has.version.0, has.version.1);
            return Err(Error::new("python.too-old").with("version", version));
        }
        if let Some(own) = &has.debugpy {
            return Ok(own.clone());
        }
        let _one = self.fetching.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = match DEBUGPY.installed(self.data()?) {
            Some(entry) => entry,
            None => self.fetch(host, DEBUGPY, true)?,
        };
        Ok(entry.parent().unwrap_or(&entry).to_path_buf())
    }

    /// How to run or debug a file, a module or tests.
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
        let own = interpreter_of(host, &project);
        let find = finder(host);
        if implementation == SCRIPT {
            let program = run::script(&project, &parse(options)?, &own, &find)?;
            if !debug {
                return Ok(program.launch());
            }
            let has = interpreter::ask(&program.interpreter)?;
            let debugpy = self.debugpy(host, &has)?;
            return program.debug(&has, &debugpy, None);
        }
        let runner = testing::runner(self.data()?)?;
        let how = testing::How {
            only: &tests,
            runner: &runner,
            interpreter: &own,
        };
        let options = parse(options)?;
        let (program, has) = testing::program(&project, &options, &how, &find, &interpreter::ask)?;
        if !debug {
            return Ok(program.launch());
        }
        let debugpy = self.debugpy(host, &has)?;
        program.debug(&has, &debugpy, Some(&runner))
    }
}

/// Tells the server of `project` which interpreter it uses now.
fn configure(host: &Host, project: &Path) {
    let settings = server::settings(project, &interpreter_of(host, project), &finder(host));
    let args = json!({ "project": project, "server": SERVER, "settings": settings });
    if let Err(error) = host.request("language/configure", args) {
        eprintln!("devforge-python: {error}");
    }
}

fn start_servers(host: &Host, projects: BTreeSet<PathBuf>) {
    for project in projects {
        let args = json!({ "project": project, "server": SERVER });
        if let Err(error) = host.request("language/start", args) {
            eprintln!("devforge-python: {error}");
        }
    }
}

/// What there is for the setting `args` asks about.
fn detect(args: &Value) -> Value {
    if args["key"] == OWN_SERVER {
        let uses = asked(args).and_then(|path| chosen(&path, &[server::PROGRAM]));
        let mut answer = detected(&on_the_path(&[server::PROGRAM]), uses);
        answer["downloads"] = json!(true);
        return answer;
    }
    let found = interpreter::all(args["project"].as_str().map(Path::new));
    let uses = asked(args).and_then(|path| chosen(&path, interpreter::NAMES));
    detected(&found, uses)
}

impl Plugin for PythonPlugin {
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
                let own = interpreter_of(host, project);
                let python = interpreter::choose(project, project, &own, &finder(host))?;
                Ok(libraries::libraries(&python))
            }
            (SDK, "detect") => Ok(sdk::answer(KIND, &sdks::all(&variable), &sdks::describe)),
            (SDK, "requirements") => Ok(requirements(host, &args)),
            (SDK, "remoteOptions" | "listRemote" | "resolve") => releases::PYTHON
                .answer(host, method, &args)
                .unwrap_or(Ok(Value::Null)),
            (SDK, "verify") => {
                let dir = args["dir"].as_str().unwrap_or_default();
                let sdk =
                    sdks::within_folder(Path::new(dir)).and_then(|python| sdks::describe(&python));
                let sdk =
                    sdk.ok_or_else(|| Error::new("native.program-not-found").with("path", dir))?;
                Ok(json!({ "toolchain": sdk.toolchain(KIND, "") }))
            }
            // The one chosen, that of the project or of the computer, and that it works.
            (SCRIPT | TEST, "sdk") => {
                let args: RunArgs = parse(args)?;
                let own = args.configuration.options["interpreter"].as_str();
                let own = own.map(str::trim).filter(|own| !own.is_empty());
                let own = own.map_or_else(|| interpreter_of(host, &args.project), Into::into);
                let find = finder(host);
                let found = interpreter::choose(&args.project, &args.project, &own, &find)?;
                interpreter::ask(&found).map(|_| Value::Null)
            }
            (SCRIPT | TEST, "launch") => self.start(host, implementation, parse(args)?, false),
            (SCRIPT | TEST, "debug") => self.start(host, implementation, parse(args)?, true),
            // The program itself listens, once it runs.
            (DEBUGGER, "adapter") => {
                Ok(json!({ "host": "127.0.0.1", "port": args["arguments"]["port"] }))
            }
            (SCRIPT, "produce") => {
                let args: SourceArgs = parse(args)?;
                Ok(run::produce(&args.project, &args.path).unwrap_or(Value::Null))
            }
            (SCRIPT, "places") => {
                let args: SourceArgs = parse(args)?;
                Ok(json!({ "places": run::places(&args.path, &args.text) }))
            }
            (TEST, "produce") => {
                let args: SourceArgs = parse(args)?;
                let made = testing::produce(&args.project, &args.path, &args.text, args.line);
                Ok(made.unwrap_or(Value::Null))
            }
            (TEST, "places") => {
                let args: SourceArgs = parse(args)?;
                Ok(json!({ "places": testing::places(&args.path, &args.text) }))
            }
            (TEST, "folder") => Ok(testing::produce_folder(&parse(args)?).unwrap_or(Value::Null)),
            (TEST, "locate") => testing::locate(&args["location"]),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        if topic == SERVICE_NOTE && event["data"]["kind"] == KIND {
            cx.libraries_changed(event["data"]["project"].as_str());
        }
        if topic == SERVICE_NOTE {
            let project = another_sdk(&event);
            if let Some(project) = project.filter(|p| self.lock().projects.contains(p)) {
                configure(cx, &project);
            }
            return;
        }
        if topic == TASK_RETRY && event["key"] == PYRIGHT.name {
            let projects = {
                let mut state = self.lock();
                state.failed = None;
                state.projects.clone()
            };
            start_servers(cx, projects);
            return;
        }
        if topic == TASK_RETRY && event["key"] == DEBUGPY.name {
            let (this, host) = (self.clone(), cx.host().clone());
            std::thread::spawn(move || {
                let _one = this.fetching.lock().unwrap_or_else(PoisonError::into_inner);
                // Its task says how it ended.
                let _ = this.fetch(&host, DEBUGPY, true);
            });
            return;
        }
        if topic != SETTINGS_CHANGED {
            return;
        }
        let changed = |setting: &str| {
            let keys = event["keys"].as_array();
            keys.is_some_and(|keys| keys.iter().any(|key| key == setting))
        };
        let projects = self.lock().projects.clone();
        if changed(OWN_INTERPRETER) {
            for project in &projects {
                configure(cx, project);
            }
        }
        if changed(OWN_SERVER) {
            start_servers(cx, projects);
        }
    }
}
