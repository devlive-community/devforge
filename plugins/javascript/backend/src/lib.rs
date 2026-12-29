//! The JavaScript and TypeScript plugin's own code: how the IDE starts TypeScript's language
//! server (see [`server`]), how it runs scripts and files (see [`run`]) and tests (see
//! [`testing`]), how it debugs them (see [`debugging`]), and how the project's own tools check
//! files (see [`eslint`]), format them (see [`prettier`]) and understand Vue components (see
//! [`vue`]).

pub mod consent;
pub mod debugging;
pub mod eslint;
pub mod prettier;
pub mod run;
pub mod sdks;
pub mod server;
pub mod testing;
pub mod vue;
pub mod wanted;
pub mod worker;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devforge_base::{Error, Result};
use devforge_native::chosen::{asked, chosen, detected};
use devforge_native::programs::variable;
use devforge_native::sdk::{self, REGISTRY, REGISTRY_TIMEOUT};
use devforge_process_sdk::{
    Component, Cx, DownloadRequest, Host, NOTICE_ACTION, NOTICE_DISMISSED, PROJECT_OPENED, Plugin,
    SERVICE_NOTE, SETTINGS_CHANGED, TASK_RETRY,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::consent::{Change, Consent};
use crate::eslint::Linters;
use crate::prettier::Formatters;
use crate::sdks::{KIND, Node};

/// The language server's id in the manifest, and its implementation's.
const SERVER: &str = "typescript";
const SERVER_CODE: &str = "server";
/// The implementations of the run configuration types.
const SCRIPT: &str = "script";
const NODE: &str = "node";
const TEST: &str = "test";
/// The implementation of the debug adapter.
const DEBUGGER: &str = "debugger";
/// The implementation that finds the programs the settings name.
const SETTINGS: &str = "settings";
/// The implementation that provides the runtimes to the toolchains plugin.
const SDK: &str = "sdk";
/// The implementation that checks files with ESLint and offers its fixes.
const ESLINT: &str = "eslint";
/// The implementation that formats files with Prettier.
const PRETTIER: &str = "prettier";
/// The language server for Vue components: its id, and its implementation's.
const VUE: &str = "vue";
/// The setting that turns the projects' own tools off.
const TOOLS_ON: &str = "javascript.projectTools";
/// The task that shows the download.
const TASK: &str = "prepare";
/// The setting naming the user's own program.
const OWN_SERVER: &str = "javascript.server";

#[derive(Debug, Default)]
struct State {
    /// The projects whose server starts once the program is there.
    waiting: BTreeSet<PathBuf>,
    preparing: bool,
    /// The projects whose Vue server starts once the user allows it.
    components: BTreeSet<PathBuf>,
    /// Those whose Vue server was started.
    started: BTreeSet<PathBuf>,
    /// The projects told that Vue components need more than they have.
    without_vue: BTreeSet<PathBuf>,
    /// Why the program could not be had, told to each project that waited, once.
    failed: Option<(Error, BTreeSet<PathBuf>)>,
    /// Those that go on without it until the download is started again.
    without: BTreeSet<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct JavaScriptPlugin {
    data: Option<PathBuf>,
    state: Arc<Mutex<State>>,
    consent: Arc<Mutex<Consent>>,
    linters: Arc<Linters>,
    formatters: Arc<Formatters>,
}

#[derive(Debug, Deserialize)]
struct LaunchArgs {
    project: PathBuf,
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

#[derive(Debug, Deserialize)]
struct CheckArgs {
    project: PathBuf,
    path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct FormatArgs {
    path: PathBuf,
    text: String,
}

#[derive(Debug, Deserialize)]
struct FixArgs {
    path: PathBuf,
    text: String,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    fix: String,
}

fn uses_tools(host: &Host) -> bool {
    !matches!(host.setting(TOOLS_ON), Ok(Some(Value::Bool(false))))
}

fn show(host: &Host, changes: Vec<Change>) {
    for change in changes {
        let told = match change {
            Change::Show(window, notice) => host.notice(&window, notice),
            Change::Clear(window, id) => host.clear_notice(&window, id),
        };
        if let Err(error) = told {
            eprintln!("devforge-javascript: a window was not told: {error}");
        }
    }
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

/// The SDK the project at `project` uses, as the toolchains plugin says: its own, else the
/// default; null for none.
fn sdk(host: &Host, project: &Path) -> Value {
    let ask = |method: &str, args: Value| {
        host.call_service(REGISTRY, method, args, REGISTRY_TIMEOUT)
            .unwrap_or_default()
    };
    let own = ask("bound", json!({ "project": project, "kind": KIND }));
    if own.is_null() {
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
        devforge_native::wanted::own(&default(), run::on_path("node"), &sdks::describe)
    })
}

/// The project of a note of the toolchains plugin that says it uses another SDK.
fn another_sdk(event: &Value) -> Option<PathBuf> {
    let data = &event["data"];
    let project = data["project"].as_str().filter(|_| data["kind"] == KIND)?;
    Some(project.into())
}

impl JavaScriptPlugin {
    /// The plugin with the data folder the IDE gave its process.
    pub fn new() -> Self {
        Self::with_data(std::env::var_os("DEVFORGE_PLUGIN_DATA").map(PathBuf::from))
    }

    pub fn with_data(data: Option<PathBuf>) -> Self {
        Self {
            consent: Arc::new(Mutex::new(Consent::load(data.as_deref()))),
            data,
            ..Self::default()
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How to start the language server for the project at `root`, or that it starts later.
    fn launch(&self, host: &Host, root: &Path) -> Result<Value> {
        let own = host.setting(OWN_SERVER).ok().flatten();
        if let Some(own) = own
            .as_ref()
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|own| !own.is_empty())
        {
            return match server::chosen(Path::new(own)) {
                Some(program) => Ok(server::answer(&program)),
                None => Err(Error::new("javascript.server-missing").with("path", own)),
            };
        }
        let package = server::Package::current()?;
        let data = self.data()?;
        let program = server::program(&data.join(package.folder()));
        if program.is_file() {
            return Ok(server::answer(&program));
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
                .name("typescript-prepare".into())
                .spawn(move || this.prepare(&host, package))
                .map_err(|e| Error::new("javascript.io").with("reason", e.to_string()))?;
            state.preparing = true;
        }
        Ok(json!({ "waiting": true }))
    }

    /// The folder the IDE gave the plugin for its files.
    fn data(&self) -> Result<&Path> {
        self.data
            .as_deref()
            .ok_or_else(|| Error::new("javascript.io").with("reason", "no data folder"))
    }

    /// How to run or debug a file or tests.
    fn start(
        &self,
        host: &Host,
        implementation: &str,
        args: RunArgs,
        debug: bool,
    ) -> Result<Value> {
        let options = args.configuration.options;
        let node = Node::of(&sdk(host, &args.project));
        let find = &|name: &str| node.find(name);
        let launch = if implementation == NODE {
            run::node(&args.project, &parse(options)?, find)?
        } else {
            let how = testing::How {
                only: &args.tests,
                data: self.data()?,
                debug,
            };
            testing::launch(&args.project, &parse(options)?, &how, find)?
        };
        let launch = node.first(launch);
        if debug {
            debugging::answer(&args.project, launch)
        } else {
            Ok(launch)
        }
    }

    fn consent(&self) -> MutexGuard<'_, Consent> {
        self.consent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the tools of `project` may run; asks the user when that is not known.
    fn may_run(&self, host: &Host, project: &Path) -> bool {
        if !uses_tools(host) {
            return false;
        }
        let (allowed, changes) = self.consent().ask(project);
        show(host, changes);
        allowed
    }

    /// A file as the project's Prettier writes it; files of projects without one are left to
    /// other formatters.
    fn format(&self, host: &Host, args: &FormatArgs) -> Result<Value> {
        let pass = json!({ "pass": true });
        let Some(project) = self.consent().project_of(&args.path) else {
            return Ok(pass);
        };
        let Some(folder) = prettier::installed(&project, &args.path) else {
            return Ok(pass);
        };
        if !self.may_run(host, &project) {
            let asking = self.consent().asking(&project);
            return Ok(if asking && uses_tools(host) {
                json!({ "reason": "prettier.asked" })
            } else {
                pass
            });
        }
        let own = Node::of(&sdk(host, &project));
        let node = run::found(&|name| own.find(name), "node")?;
        self.formatters
            .format(&node, &folder, &args.path, &args.text)
    }

    /// How to start the server for the Vue components of `project`, once its tools may run.
    fn components(&self, host: &Host, project: &Path) -> Result<Value> {
        let waiting = json!({ "waiting": true });
        let Some(checker) = vue::checker(project) else {
            if uses_tools(host) && self.lock().without_vue.insert(project.to_path_buf()) {
                let changes = self.consent().without_vue(project);
                show(host, changes);
            }
            return Ok(waiting);
        };
        // Told first, so that the answer finds it.
        self.lock().components.insert(project.to_path_buf());
        if !self.may_run(host, project) {
            return Ok(waiting);
        }
        {
            let mut state = self.lock();
            state.components.remove(project);
            state.started.insert(project.to_path_buf());
        }
        let own = Node::of(&sdk(host, project));
        vue::answer(self.data()?, &checker, &|name| own.find(name))
    }

    /// `project` uses another Node.js: what runs on the one before starts anew.
    fn another_runtime(&self, host: &Host, project: PathBuf) {
        self.linters.stop();
        self.formatters.stop();
        if self.lock().started.contains(&project) {
            let args = json!({ "project": project, "server": VUE });
            if let Err(error) = host.request("language/start", args) {
                eprintln!("devforge-javascript: {error}");
            }
        }
        if let Err(error) = host.check_files() {
            eprintln!("devforge-javascript: open files are not checked again: {error}");
        }
    }

    /// Starts the Vue servers that waited for the user.
    fn start_components(&self, host: &Host) {
        let waiting = std::mem::take(&mut self.lock().components);
        for project in waiting {
            let args = json!({ "project": project, "server": VUE });
            if let Err(error) = host.request("language/start", args) {
                eprintln!("devforge-javascript: {error}");
            }
        }
    }

    /// What the project's ESLint finds in a file, once the user allowed it to run.
    fn check(&self, host: &Host, args: &CheckArgs) -> Result<Value> {
        let Some(setup) = eslint::setup(&args.project, &args.path) else {
            return Ok(Value::Null);
        };
        if !self.may_run(host, &args.project) {
            return Ok(Value::Null);
        }
        let outcome = Node::of(&sdk(host, &args.project))
            .find("node")
            .ok_or_else(|| Error::new("javascript.program-missing").with("program", "node"))
            .and_then(|node| self.linters.check(&node, &setup, &args.path));
        let reason = outcome.as_ref().err().map(|error| {
            let reason = error.params().get("reason");
            reason.map_or_else(|| error.to_string(), ToString::to_string)
        });
        let changes = self.consent().outcome(&args.project, reason.as_deref());
        show(host, changes);
        outcome
    }

    /// Downloads the program, then starts the servers that wait for it.
    fn prepare(&self, host: &Host, package: server::Package) {
        let outcome = host
            .start_retryable_task(TASK, "task.prepare", json!({}), true)
            .and_then(|task| match self.fetch(host, &task, package) {
                Ok(()) => {
                    let _ = task.succeed();
                    Ok(())
                }
                Err(error) => {
                    let _ = task.fail(&error);
                    Err(error)
                }
            });
        let waiting = {
            let mut state = self.lock();
            state.preparing = false;
            let waiting = std::mem::take(&mut state.waiting);
            state.failed = outcome.err().map(|error| (error, waiting.clone()));
            if state.failed.is_some() {
                state.without.extend(waiting.iter().cloned());
            }
            waiting
        };
        // Each asks `launch` again, which now answers how to start it or why it cannot.
        for project in waiting {
            let args = json!({ "project": project, "server": SERVER });
            if let Err(error) = host.request("language/start", args) {
                eprintln!("devforge-javascript: {error}");
            }
        }
    }

    fn fetch(
        &self,
        host: &Host,
        task: &devforge_process_sdk::Task,
        package: server::Package,
    ) -> Result<()> {
        let data = self.data.as_deref().unwrap_or(Path::new(""));
        task.progress(None, Some("task.prepare.download"))?;
        let done = host.download(&DownloadRequest {
            url: package.url(),
            path: format!("downloads/typescript-{}.tgz", server::VERSION),
            checksum: Some(json!({ "algorithm": "sha512", "value": package.sha512 })),
            task: Some(TASK.into()),
            component: Some(Component {
                name: "TypeScript".into(),
                version: Some(server::VERSION.into()),
                license: Some("Apache-2.0".into()),
                size: Some(package.size),
                why: Some("download.typescript".into()),
                setting: Some("javascript.server".into()),
                ..Component::default()
            }),
            ..DownloadRequest::default()
        })?;
        task.progress(None, Some("task.prepare.unpack"))?;
        let file = Path::new(&done.path);
        let unpacked = server::unpack(file, &data.join(package.folder()));
        let _ = std::fs::remove_file(file);
        unpacked
    }
}

impl Plugin for JavaScriptPlugin {
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            (SERVER_CODE, "launch") => {
                let LaunchArgs { project } = parse(args)?;
                self.launch(host, &project)
            }
            (SETTINGS, "detect") => {
                let package = server::Package::current()?;
                let own = server::program(&self.data()?.join(package.folder()));
                let found: Vec<_> = Some(own).filter(|p| p.is_file()).into_iter().collect();
                let uses = asked(&args).and_then(|path| server::chosen(&path));
                let mut answer = detected(&found, uses);
                answer["downloads"] = json!(true);
                Ok(answer)
            }
            (SDK, "detect") => Ok(sdk::answer(KIND, &sdks::all(&variable), &sdks::describe)),
            (SDK, "requirements") => Ok(requirements(host, &args)),
            (SDK, "verify") => {
                let dir = args["dir"].as_str().unwrap_or_default();
                let sdk = chosen(Path::new(dir), &["node"]).and_then(|node| sdks::describe(&node));
                let sdk =
                    sdk.ok_or_else(|| Error::new("native.program-not-found").with("path", dir))?;
                Ok(json!({ "toolchain": sdk.toolchain(KIND, "") }))
            }
            (VUE, "launch") => {
                let LaunchArgs { project } = parse(args)?;
                self.components(host, &project)
            }
            (PRETTIER, "format") => self.format(host, &parse(args)?),
            (ESLINT, "check") => self.check(host, &parse(args)?),
            (ESLINT, "quickFixes") => {
                let args: FixArgs = parse(args)?;
                Ok(self.linters.fixes(&args.path, &args.text, args.offset))
            }
            (ESLINT, "quickFix") => {
                let args: FixArgs = parse(args)?;
                Ok(self.linters.fix(&args.path, &args.text, &args.fix))
            }
            (SCRIPT, "launch") => {
                let RunArgs {
                    project,
                    configuration,
                    ..
                } = parse(args)?;
                let own = Node::of(&sdk(host, &project));
                let find = &|name: &str| own.find(name);
                let launch = run::script(&project, &parse(configuration.options)?, find)?;
                Ok(own.first(launch))
            }
            (SCRIPT, "sdk") => {
                // The package manager the project uses, which may bring its own.
                self.call_extension(host, SCRIPT, "launch", args)
            }
            (NODE | TEST, "sdk") => {
                let args: RunArgs = parse(args)?;
                let own = Node::of(&sdk(host, &args.project));
                own.find("node")
                    .map(|_| Value::Null)
                    .ok_or_else(|| Error::new("javascript.program-missing").with("program", "node"))
            }
            (NODE | TEST, "launch") => self.start(host, implementation, parse(args)?, false),
            (NODE | TEST, "debug") => self.start(host, implementation, parse(args)?, true),
            (TEST, "folder") => Ok(testing::produce_folder(&parse(args)?).unwrap_or(Value::Null)),
            (TEST, "locate") => testing::locate(&args["location"]),
            (TEST, "produce") => {
                let args: SourceArgs = parse(args)?;
                let made = testing::produce(&args.project, &args.path, &args.text, args.line);
                Ok(made.unwrap_or(Value::Null))
            }
            (TEST, "places") => {
                let args: SourceArgs = parse(args)?;
                Ok(json!({ "places": testing::places(&args.path, &args.text) }))
            }
            (DEBUGGER, "adapter") => {
                let project = PathBuf::from(args["project"].as_str().unwrap_or_default());
                let own = Node::of(&sdk(host, &project));
                debugging::adapter(self.data()?, &|name| own.find(name))
            }
            (SCRIPT, "produce") => {
                let SourceArgs {
                    project,
                    path,
                    text,
                    line,
                } = parse(args)?;
                Ok(run::produce_script(&project, &path, &text, line).unwrap_or(Value::Null))
            }
            (NODE, "produce") => {
                let args: SourceArgs = parse(args)?;
                Ok(run::produce_node(&args.project, &args.path).unwrap_or(Value::Null))
            }
            (SCRIPT, "places") => {
                let args: SourceArgs = parse(args)?;
                let places = run::places(&args.project, &args.path, &args.text);
                Ok(json!({ "places": places }))
            }
            (SCRIPT, "choices") => {
                let choices = match (args["key"].as_str(), args["project"].as_str()) {
                    (Some("script"), Some(project)) => run::choices(Path::new(project)),
                    _ => Vec::new(),
                };
                Ok(json!({ "choices": choices }))
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        let host = cx.host();
        let text = |key: &str| event.get(key).and_then(Value::as_str).unwrap_or_default();
        let (window, about) = (text("window"), text("id"));
        let mut again = false;
        if topic == SERVICE_NOTE {
            if let Some(project) = another_sdk(&event) {
                self.another_runtime(host, project);
            }
            return;
        }
        if topic == TASK_RETRY && text("key") == TASK {
            let projects = {
                let mut state = self.lock();
                state.failed = None;
                std::mem::take(&mut state.without)
            };
            for project in projects {
                let args = json!({ "project": project, "server": SERVER });
                if let Err(error) = host.request("language/start", args) {
                    eprintln!("devforge-javascript: {error}");
                }
            }
            return;
        }
        let changes = match topic {
            PROJECT_OPENED => self.consent().opened(window, Path::new(text("project"))),
            NOTICE_DISMISSED if about == consent::NOTICE => self.consent().close(window),
            NOTICE_ACTION if about == consent::NOTICE && text("action") == consent::ALLOW => {
                again = true;
                self.consent().allow(window)
            }
            NOTICE_ACTION if about == consent::NOTICE && text("action") == consent::NEVER => {
                if let Err(error) = host.set_setting(TOOLS_ON, Value::Bool(false)) {
                    eprintln!("devforge-javascript: the tools were not turned off: {error}");
                }
                self.consent().close(window)
            }
            SETTINGS_CHANGED
                if event["keys"]
                    .as_array()
                    .is_some_and(|keys| keys.iter().any(|key| key == TOOLS_ON)) =>
            {
                again = true;
                if uses_tools(host) {
                    Vec::new()
                } else {
                    self.linters.stop();
                    self.formatters.stop();
                    self.consent().forget()
                }
            }
            _ => return,
        };
        show(host, changes);
        if again {
            self.start_components(host);
        }
        if again && let Err(error) = host.check_files() {
            eprintln!("devforge-javascript: open files are not checked again: {error}");
        }
    }
}
