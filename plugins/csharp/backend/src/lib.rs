//! The C# plugin's own code: what the editor shows of a file and completes in it (see [`read`];
//! what .NET and packages bring is read from their assemblies, see [`metadata`]), and how
//! projects and tests are run ([`run`]). The language server is the user's; a missing one is
//! installed with `dotnet tool install` when the user asks, and is asked before the plugin
//! itself.

pub mod debugging;
pub mod lex;
pub mod metadata;
pub mod programs;
pub mod project;
pub mod read;
pub mod run;
pub mod runner;
pub mod wanted;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use devforge_base::{Error, Result};
use devforge_classes::{File, World, service, structure};
use devforge_native::chosen::{asked, chosen, detected};
use devforge_native::lldb;
use devforge_native::sdk::{self, REGISTRY, REGISTRY_TIMEOUT};
use devforge_process_sdk::project_files::ProjectFiles;
use devforge_process_sdk::{
    Component, Cx, DOWNLOAD_TIMEOUT, Host, NOTICE_ACTION, NOTICE_DISMISSED, PROJECT_OPENED, Plugin,
    SERVICE_NOTE, SETTINGS_CHANGED, TASK_CANCELLED, TASK_RETRY,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::debugging::Debugger;
use crate::programs::{DOTNET, KIND};

/// The language server's id in the manifest.
const SERVER: &str = "csharp-ls";
/// The settings naming the user's own programs.
const OWN_DOTNET: &str = "csharp.dotnet";
const OWN_SERVER: &str = "csharp.server";
const OWN_DEBUGGER: &str = "csharp.debugger";
/// The resource netcoredbg is, and the task that downloads it.
const DEBUGGER: &str = "debugger";
/// The notice that offers to install the language server, the task that does, and its button.
const NOTICE: &str = "install-csharp-ls";
const INSTALL: &str = "install";
/// How often a running installation is looked at.
const PAUSE: Duration = Duration::from_millis(100);

/// The assemblies a project uses, read, and what they were found by.
#[derive(Debug, Clone)]
struct Libraries {
    dotnet: PathBuf,
    /// When the project was restored last.
    restored: Option<SystemTime>,
    files: Vec<Arc<File>>,
}

#[derive(Debug, Default)]
struct Installing {
    /// The project each window shows.
    windows: BTreeMap<String, PathBuf>,
    /// The projects whose language server is wanted, and those that wait for it.
    projects: BTreeSet<PathBuf>,
    waiting: BTreeSet<PathBuf>,
    refused: bool,
    running: Option<Arc<Mutex<Child>>>,
}

#[derive(Debug)]
struct State {
    files: ProjectFiles<File>,
    /// Every assembly read, by its path; none for what holds no types.
    assemblies: Mutex<HashMap<PathBuf, Option<Arc<File>>>>,
    /// Those of each project file; one is read at a time.
    libraries: Mutex<HashMap<PathBuf, Libraries>>,
    /// The `dotnet` each project uses, until something changes.
    used: Mutex<HashMap<PathBuf, PathBuf>>,
    server: Mutex<Installing>,
    /// Held while the debugger is downloaded, so that it is only once.
    fetching: Mutex<()>,
}

#[derive(Debug, Clone)]
pub struct CsharpPlugin(Arc<State>);

fn is_csharp(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".cs")
}

impl Default for CsharpPlugin {
    fn default() -> Self {
        Self(Arc::new(State {
            files: ProjectFiles::new(is_csharp, read::read),
            assemblies: Mutex::default(),
            libraries: Mutex::default(),
            used: Mutex::default(),
            server: Mutex::default(),
            fetching: Mutex::default(),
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

fn io_error(error: &std::io::Error) -> Error {
    Error::new("csharp.io").with("reason", error.to_string())
}

fn told(outcome: Result<()>) {
    if let Err(error) = outcome {
        eprintln!("devforge-csharp: {error}");
    }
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
    let wanted = wanted::wanted(project);
    let range = wanted.as_ref().map(|wanted| wanted.range.clone());
    devforge_native::wanted::answer(KIND, wanted, || {
        let own = setting(host, OWN_DOTNET);
        let default = if own.is_empty() {
            default()
        } else {
            Value::Null
        };
        let dotnet = sdk::program(&default, DOTNET).or_else(|| programs::dotnet(&own).ok())?;
        // One `dotnet` has several, and takes the one asked for.
        let all = programs::versions(&dotnet);
        let fits = |version: &&String| range.as_ref().is_some_and(|range| range.meets(version));
        all.iter().find(fits).or(all.last()).cloned()
    })
}

/// The `dotnet` the project at `project` uses: its own, else the one in the settings, else the
/// default, else the first there is.
fn dotnet(host: &Host, project: &Path) -> Result<PathBuf> {
    let ask = |method: &str, args: Value| {
        host.call_service(REGISTRY, method, args, REGISTRY_TIMEOUT)
            .unwrap_or_default()
    };
    let bound = ask("bound", json!({ "project": project, "kind": KIND }));
    if let Some(program) = sdk::program(&bound, DOTNET) {
        return Ok(program);
    }
    let own = setting(host, OWN_DOTNET);
    if own.is_empty()
        && let Some(program) = sdk::program(&ask("default", json!({ "kind": KIND })), DOTNET)
    {
        return Ok(program);
    }
    programs::dotnet(&own)
}

/// What there is for the setting `args` asks about.
fn detect(args: &Value) -> Value {
    if args["key"] == OWN_SERVER {
        let uses = asked(args).and_then(|path| chosen(&path, &[programs::SERVER]));
        return detected(&programs::servers(), uses);
    }
    if args["key"] == OWN_DEBUGGER {
        let uses = asked(args).and_then(|path| chosen(&path, &[debugging::PROGRAM]));
        return detected(&programs::debuggers(), uses);
    }
    let found: Vec<PathBuf> = programs::all()
        .into_iter()
        .map(|(_, dotnet)| dotnet)
        .collect();
    detected(
        &found,
        asked(args).and_then(|path| chosen(&path, &[DOTNET])),
    )
}

impl CsharpPlugin {
    /// The `dotnet` `project` uses, asked for once.
    fn used(&self, host: &Host, project: &Path) -> Option<PathBuf> {
        if let Some(dotnet) = lock(&self.0.used).get(project) {
            return Some(dotnet.clone());
        }
        let found = dotnet(host, project).ok()?;
        lock(&self.0.used).insert(project.to_path_buf(), found.clone());
        Some(found)
    }

    /// The assembly at `path`, read once.
    fn assembly(&self, path: &Path) -> Option<Arc<File>> {
        if let Some(known) = lock(&self.0.assemblies).get(path) {
            return known.clone();
        }
        let bytes = std::fs::read(path).ok();
        let file = bytes.and_then(|bytes| metadata::read(path, &bytes));
        let file = file.map(Arc::new);
        lock(&self.0.assemblies).insert(path.to_path_buf(), file.clone());
        file
    }

    /// What .NET and its packages bring to the project file `own`.
    fn libraries(&self, dotnet: &Path, own: Option<&Path>) -> Vec<Arc<File>> {
        let key = own.unwrap_or(Path::new("")).to_path_buf();
        let restored = own
            .and_then(Path::parent)
            .and_then(|dir| dir.join("obj/project.assets.json").metadata().ok())
            .and_then(|about| about.modified().ok());
        let mut libraries = lock(&self.0.libraries);
        if let Some(known) = libraries.get(&key)
            && known.dotnet == dotnet
            && known.restored == restored
        {
            return known.files.clone();
        }
        let Some((_, root)) = programs::newest(dotnet) else {
            return Vec::new();
        };
        let paths = project::assemblies(&root, own);
        let count = std::thread::available_parallelism()
            .map_or(2, usize::from)
            .min(8);
        let size = paths.len().div_ceil(count).max(1);
        let files: Vec<Arc<File>> = std::thread::scope(|scope| {
            let read = |paths: &[PathBuf]| -> Vec<Arc<File>> {
                paths
                    .iter()
                    .filter_map(|path| self.assembly(path))
                    .collect()
            };
            let parts: Vec<_> = paths
                .chunks(size)
                .map(|paths| scope.spawn(move || read(paths)))
                .collect();
            let parts = parts.into_iter().filter_map(|part| part.join().ok());
            parts.flatten().collect()
        });
        let known = Libraries {
            dotnet: dotnet.to_path_buf(),
            restored,
            files: files.clone(),
        };
        libraries.insert(key, known);
        files
    }

    fn world(&self, cx: &Cx, path: &Path, text: &str) -> World {
        let files = &self.0.files;
        let root = files.root(cx, path);
        let unsaved = files.unsaved(cx, path);
        let mut all = files.all(root.as_deref(), path, text, &unsaved);
        let own = project::nearest(root.as_deref().unwrap_or(path), path);
        let mut spaces: Vec<String> = own.as_deref().map(project::spaces).unwrap_or_default();
        spaces.extend(
            all.iter()
                .flat_map(|file| read::everywhere(file))
                .map(str::to_string),
        );
        if let Some(dotnet) = self.used(cx, root.as_deref().unwrap_or(path)) {
            all.extend(self.libraries(&dotnet, own.as_deref()));
        }
        World::new(all).with_spaces(spaces)
    }

    fn launch_server(&self, host: &Host, project: &Path) -> Result<Value> {
        lock(&self.0.server).projects.insert(project.to_path_buf());
        let Some(program) = programs::server(&setting(host, OWN_SERVER))? else {
            let windows = {
                let mut state = lock(&self.0.server);
                state.waiting.insert(project.to_path_buf());
                let shown = state.windows.iter().filter(|(_, shown)| *shown == project);
                let shown: Vec<String> = shown.map(|(window, _)| window.clone()).collect();
                if state.refused { Vec::new() } else { shown }
            };
            for window in windows {
                told(offer(host, &window));
            }
            // The plugin itself answers until there is one.
            return Ok(json!({ "waiting": true }));
        };
        let dotnet = dotnet(host, project)?;
        let mut env = json!({});
        // It looks for .NET where Microsoft's installers put it.
        if let Some((_, root)) = programs::newest(&dotnet) {
            env["DOTNET_ROOT"] = json!(root);
        }
        let folder = dotnet.parent().map(Path::to_path_buf);
        let path = std::env::var_os("PATH").unwrap_or_default();
        let folders = folder.into_iter().chain(std::env::split_paths(&path));
        if let Ok(path) = std::env::join_paths(folders) {
            env["PATH"] = json!(path.to_string_lossy());
        }
        Ok(json!({ "command": program, "env": env }))
    }

    /// Installs the language server in a task of its own, then starts it where it is wanted.
    fn install(&self, host: &Host) {
        self.clear(host);
        if lock(&self.0.server).running.is_some() {
            return;
        }
        let (this, host) = (self.clone(), host.clone());
        let started = std::thread::Builder::new()
            .name("csharp-install".into())
            .spawn(move || {
                let params = json!({ "name": programs::SERVER });
                let task = match host.start_task(NOTICE, "task.install", params, true) {
                    Ok(task) => task,
                    Err(error) => return told(Err(error)),
                };
                let installed = this.run_install(&host);
                lock(&this.0.server).running = None;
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

    fn run_install(&self, host: &Host) -> Result<()> {
        let dotnet = programs::dotnet(&setting(host, OWN_DOTNET))?;
        let mut command = Command::new(&dotnet);
        command
            .args(["tool", "install", "--global", programs::SERVER])
            // Not a project, whose settings would be used.
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        devforge_base::programs::quiet(&mut command);
        let mut child = command.spawn().map_err(|e| io_error(&e))?;
        let errors = child.stderr.take();
        let child = Arc::new(Mutex::new(child));
        lock(&self.0.server).running = Some(Arc::clone(&child));
        let said = errors.map(|errors| std::io::read_to_string(errors).unwrap_or_default());
        let status = loop {
            if let Some(status) = lock(&child).try_wait().map_err(|e| io_error(&e))? {
                break status;
            }
            std::thread::sleep(PAUSE);
        };
        if status.success() {
            return Ok(());
        }
        if status.code().is_none() {
            return Err(Error::cancelled());
        }
        let said = said.unwrap_or_default();
        let last = said.trim().lines().last().unwrap_or_default().to_string();
        Err(Error::new("csharp.install-failed")
            .with("name", programs::SERVER)
            .with("reason", last))
    }

    /// netcoredbg: the user's own, one on the `PATH`, or the one this plugin has downloaded.
    fn debugger(&self, host: &Host) -> Result<PathBuf> {
        let own = setting(host, OWN_DEBUGGER);
        if !own.is_empty() {
            return chosen(Path::new(&own), &[debugging::PROGRAM])
                .ok_or_else(|| Error::new("csharp.program-not-found").with("path", own));
        }
        if let Some(found) = programs::debuggers().into_iter().next() {
            return Ok(found);
        }
        let _one = lock(&self.0.fetching);
        fetch_debugger(host)
    }

    /// No window offers to install the language server any more.
    fn clear(&self, host: &Host) {
        let windows: Vec<String> = lock(&self.0.server).windows.keys().cloned().collect();
        for window in windows {
            told(host.clear_notice(&window, NOTICE));
        }
    }

    /// The language server is there now, or another one: it starts where it is wanted.
    fn there(&self, host: &Host) {
        self.clear(host);
        let projects = {
            let mut state = lock(&self.0.server);
            state.waiting.clear();
            state.projects.clone()
        };
        for project in projects {
            restart(host, &project);
        }
    }

    /// `window` shows `project` now, or shows it anew.
    fn opened(&self, host: &Host, window: &str, project: &Path) {
        let wanted = {
            let mut state = lock(&self.0.server);
            state.windows.insert(window.into(), project.to_path_buf());
            state.waiting.contains(project) && !state.refused
        };
        told(if wanted {
            offer(host, window)
        } else {
            host.clear_notice(window, NOTICE)
        });
    }
}

/// Downloads netcoredbg unless it is here, once the user agrees; where its program is.
fn fetch_debugger(host: &Host) -> Result<PathBuf> {
    let params = json!({ "name": debugging::PROGRAM });
    let task = host.start_retryable_task(DEBUGGER, "task.prepare", params, true)?;
    let component = Component {
        name: debugging::PROGRAM.into(),
        why: Some("download.debugger".into()),
        setting: Some(OWN_DEBUGGER.into()),
        wanted: true,
        ..Component::default()
    };
    let fetched = host
        .request_within(
            DOWNLOAD_TIMEOUT,
            "resources/ensure",
            json!({ "id": DEBUGGER, "task": DEBUGGER, "component": component }),
        )
        .and_then(|resource| {
            let folder = Path::new(resource["path"].as_str().unwrap_or_default());
            chosen(&folder.join(debugging::PROGRAM), &[debugging::PROGRAM])
                .ok_or_else(|| Error::new("csharp.debugger-missing"))
        });
    match &fetched {
        Ok(_) => told(task.succeed()),
        Err(error) => told(task.fail(error)),
    }
    fetched
}

fn restart(host: &Host, project: &Path) {
    let args = json!({ "project": project, "server": SERVER });
    told(host.request("language/start", args).map(drop));
}

/// Has `window` offer to install the language server.
fn offer(host: &Host, window: &str) -> Result<()> {
    host.notice(
        window,
        json!({
            "id": NOTICE,
            "tone": "info",
            "message": "missing.server",
            "actions": [{ "id": INSTALL, "label": "missing.install", "primary": true }],
        }),
    )
}

impl Plugin for CsharpPlugin {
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
                Ok(match method {
                    "completion" => service::complete(&world, offset),
                    "definition" => service::definition(&world, offset),
                    _ => service::hover(&world, offset),
                })
            }
            ("server", "launch") => {
                let project = args["project"].as_str().unwrap_or_default();
                self.launch_server(cx, Path::new(project))
            }
            ("settings", "detect") => Ok(detect(&args)),
            ("sdk", "detect") => Ok(sdk::answer(KIND, &programs::all(), &programs::describe)),
            ("sdk", "requirements") => Ok(requirements(cx, &args)),
            ("sdk", "verify") => {
                let dir = args["dir"].as_str().unwrap_or_default();
                let sdk = chosen(Path::new(dir), &[DOTNET])
                    .and_then(|dotnet| programs::describe(&dotnet))
                    .ok_or_else(|| Error::new("native.program-not-found").with("path", dir))?;
                Ok(json!({ "toolchain": sdk.toolchain(KIND, "") }))
            }
            ("program" | "test", "sdk") => {
                let args: RunArgs = parse(args)?;
                dotnet(cx, &args.project).map(|_| Value::Null)
            }
            (DEBUGGER, "adapter") => Ok(lldb::reached(&args["arguments"])),
            ("program" | "test", "launch" | "debug") => {
                let RunArgs {
                    project,
                    configuration: Configuration { options },
                    tests,
                } = parse(args)?;
                let dotnet = dotnet(cx, &project)?;
                let own = std::env::current_exe().map_err(|e| io_error(&e))?;
                let debugged = method == "debug";
                let launch = if implementation == "program" {
                    run::program(&project, &parse(options)?, &dotnet)?
                } else {
                    let options: run::TestOptions = parse(options)?;
                    if debugged && debugging::several(&project.join(options.project.trim())) {
                        return Err(Error::new("csharp.debug-one-project"));
                    }
                    run::tests(&project, &options, &tests, &dotnet, &own)?
                };
                if !debugged {
                    return Ok(launch);
                }
                let debugger = Debugger {
                    program: self.debugger(cx)?,
                    port: lldb::free_port()?,
                };
                Ok(run::debugged(launch, &own, &debugger))
            }
            ("program" | "test", "places") => {
                let SourceArgs {
                    project,
                    path,
                    text,
                    ..
                } = parse(args)?;
                let places = match implementation {
                    "program" => run::program_places(&project, &path, &text),
                    _ => run::test_places(&project, &path, &text),
                };
                Ok(json!({ "places": places }))
            }
            ("program" | "test", "produce") => {
                let SourceArgs {
                    project,
                    path,
                    text,
                    line,
                } = parse(args)?;
                let made = match implementation {
                    "program" => run::produce_program(&project, &path, &text),
                    _ => run::produce_test(&project, &path, &text, line),
                };
                Ok(made.unwrap_or(Value::Null))
            }
            ("test", "folder") => Ok(run::produce_folder(&parse(args)?).unwrap_or(Value::Null)),
            ("test", "locate") => {
                let location = &args["location"];
                let project = Path::new(location["project"].as_str().unwrap_or_default());
                let files = self
                    .0
                    .files
                    .all(Some(project), Path::new(""), "", &HashMap::new());
                let mut found = files.iter().filter_map(|file| run::locate(file, location));
                found
                    .next()
                    .ok_or_else(|| Error::new("csharp.test-not-found"))
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        let text = |key: &str| event[key].as_str().unwrap_or_default();
        match topic {
            PROJECT_OPENED => self.opened(cx, text("window"), Path::new(text("project"))),
            NOTICE_ACTION if text("id") == NOTICE && text("action") == INSTALL => self.install(cx),
            NOTICE_DISMISSED if text("id") == NOTICE => {
                lock(&self.0.server).refused = true;
                self.clear(cx);
            }
            TASK_RETRY if text("key") == DEBUGGER => {
                let (this, host) = (self.clone(), cx.host().clone());
                std::thread::spawn(move || {
                    let _one = lock(&this.0.fetching);
                    // Its task says how it ended.
                    let _ = fetch_debugger(&host);
                });
            }
            TASK_CANCELLED if text("key") == NOTICE => {
                let running = lock(&self.0.server).running.clone();
                if let Some(child) = running {
                    let _ = lock(&child).kill();
                }
            }
            SERVICE_NOTE if event["data"]["kind"] == KIND => {
                lock(&self.0.used).clear();
                let project = event["data"]["project"].as_str().map(PathBuf::from);
                let wanted = |p: &PathBuf| lock(&self.0.server).projects.contains(p);
                if let Some(project) = project.filter(wanted) {
                    restart(cx, &project);
                }
            }
            SETTINGS_CHANGED => {
                let keys = event["keys"].as_array();
                let changed =
                    |own: &str| keys.is_some_and(|keys| keys.iter().any(|key| key == own));
                if changed(OWN_DOTNET) {
                    lock(&self.0.used).clear();
                }
                if changed(OWN_DOTNET) || changed(OWN_SERVER) {
                    self.there(cx);
                }
            }
            _ => {}
        }
    }
}
