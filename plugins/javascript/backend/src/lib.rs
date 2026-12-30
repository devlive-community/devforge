//! The JavaScript and TypeScript plugin's own code: how the IDE starts TypeScript's language
//! server (see [`server`]), how it runs scripts and files (see [`run`]) and tests (see
//! [`testing`]) and how it debugs them (see [`debugging`]).

pub mod debugging;
mod releases;
pub mod run;
pub mod sdks;
pub mod server;
pub mod testing;
pub mod wanted;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devforge_base::{Error, Result};
use devforge_ignore::Reach;
use devforge_native::chosen::{asked, chosen, detected};
use devforge_native::programs::variable;
use devforge_native::sdk::{self, REGISTRY, REGISTRY_TIMEOUT};
use devforge_node::node::{KIND, Node, on_path};
use devforge_process_sdk::{Component, Cx, DownloadRequest, Host, Plugin, TASK_RETRY};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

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
/// The task that shows the download.
const TASK: &str = "prepare";
/// The setting naming the user's own program.
const OWN_SERVER: &str = "javascript.server";

#[derive(Debug, Default)]
struct State {
    /// The projects whose server starts once the program is there.
    waiting: BTreeSet<PathBuf>,
    preparing: bool,
    /// Why the program could not be had, told to each project that waited, once.
    failed: Option<(Error, BTreeSet<PathBuf>)>,
    /// Those that go on without it until the download is started again.
    without: BTreeSet<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct JavaScriptPlugin {
    data: Option<PathBuf>,
    state: Arc<Mutex<State>>,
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

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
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
        devforge_native::wanted::own(&default(), on_path("node"), &sdks::describe)
    })
}

impl JavaScriptPlugin {
    /// The plugin with the data folder the IDE gave its process.
    pub fn new() -> Self {
        Self::with_data(std::env::var_os("DEVFORGE_PLUGIN_DATA").map(PathBuf::from))
    }

    pub fn with_data(data: Option<PathBuf>) -> Self {
        Self {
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
        let node = Node::of_project(host, &args.project);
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
            // `.npmignore`
            ("ignore", "completion") => devforge_ignore::answer(args, Reach::Everywhere),
            (SDK, "detect") => Ok(sdk::answer(KIND, &sdks::all(&variable), &sdks::describe)),
            (SDK, "requirements") => Ok(requirements(host, &args)),
            (SDK, "remoteOptions" | "listRemote" | "resolve") => releases::NODE
                .answer(host, method, &args)
                .unwrap_or(Ok(Value::Null)),
            (SDK, "verify") => {
                let dir = args["dir"].as_str().unwrap_or_default();
                let sdk = chosen(Path::new(dir), &["node"]).and_then(|node| sdks::describe(&node));
                let sdk =
                    sdk.ok_or_else(|| Error::new("native.program-not-found").with("path", dir))?;
                Ok(json!({ "toolchain": sdk.toolchain(KIND, "") }))
            }
            (SCRIPT, "launch") => {
                let RunArgs {
                    project,
                    configuration,
                    ..
                } = parse(args)?;
                let own = Node::of_project(host, &project);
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
                let own = Node::of_project(host, &args.project);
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
                let own = Node::of_project(host, &project);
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
        if topic != TASK_RETRY || event["key"] != TASK {
            return;
        }
        let projects = {
            let mut state = self.lock();
            state.failed = None;
            std::mem::take(&mut state.without)
        };
        for project in projects {
            let args = json!({ "project": project, "server": SERVER });
            if let Err(error) = cx.host().request("language/start", args) {
                eprintln!("devforge-javascript: {error}");
            }
        }
    }
}
