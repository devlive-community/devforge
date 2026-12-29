//! Running run configurations: their processes and the output the console shows.
//!
//! Starting a configuration (`run/start {name}`) makes an execution at once, in state
//! `starting`; how to run it (see [`crate::run_configurations`]) is worked out and the process
//! started on a thread of its own, since a plugin may take a while to answer. Its standard
//! output and error are kept (the last [`OUTPUT_LIMIT`] bytes) and sent to the window as they
//! come; the window can type into its standard input.
//!
//! The window that started an execution hears about it: `run/execution` (its summary,
//! whenever its state changes) and `run/output` (`{execution, stream, text}`, `stream` one of
//! `stdout`, `stderr` and `command`, the command line it runs). It asks `run/executions`,
//! `run/output` (`{execution}`, what was kept), `run/stop`, `run/input` (`{execution, text}`)
//! and `run/close` (`{execution}`, stopping it first).
//!
//! Debugging a configuration (`run/start {name, debug: true}`) asks its type how (see
//! [`crate::run_configurations`]), starts the program it names if any, waits for the text it
//! says the program writes once ready, and has the debugger (see [`crate::debugger`]) start a
//! session with the execution's id; the adapter's output goes to the console as stream
//! `console` (or `stdout` / `stderr`). Without a program of its own, the execution lasts as
//! long as its session.
//!
//! An execution of a type that runs tests (see [`crate::test_events`]) keeps their tree:
//! `run/test` (`{execution, node}`) tells the window of each change, `run/tests`
//! (`{execution}` → `{nodes, unsteady}`) gives the whole tree and the ids of the tests that
//! lately passed and failed by turns, which `run/unsteady` (`{execution, tests}`) tells once a
//! run has ended; `run/testEnds` (`{execution, test}` → `[{ended, passed, millis?}]`) gives how
//! one ended before (see [`crate::run_history`]), `run/locate` (`{execution, location}` →
//! `{path, line?}`) asks the type's plugin where a test is written. `run/start` may name the
//! tests to run (`tests`, their ids), such as the ones that failed.
//!
//! `run/startHere` (`{path, text, line, debug?}` → `{configuration, execution}`) runs what is
//! at a line of a file being edited, from the types that make configurations (see
//! [`crate::run_configurations`]): a saved configuration of the same type and options, else
//! the one made, kept as temporary and listed by `run/configurations` (`temporary`) until saved
//! (`run/save`) or deleted (`run/delete`); it fails `run.here.nothing` when none applies.
//!
//! Both start requests take `coverage: true` to measure which lines the run goes through, for
//! types a plugin measures (see [`crate::coverage`]).
//!
//! A file or folder of the project view is started with it too, without `text`; `run/items`
//! tells what it can run (see [`crate::run_items`]).
//!
//! Before anything starts, not even what runs before it, a type that needs an SDK says whether
//! there is one (`sdk`). When there is none the start fails with its error, whose parameter `sdk`
//! is the kind to choose one of.
//!
//! `run/places` (`{path, text}` → `[{line, name, type, tests, debuggable, coverable, location?}]`) tells which lines
//! of a file being edited can be run so, for the editor to mark; `run/startHere` takes the
//! `type` of the one chosen. `location` is how the test runner describes what is there (see
//! `run/test`), for the editor to show how it last ended.
//!
//! A summary's `addresses` are where the program said it can be reached (see
//! [`crate::run_addresses`]). A plugin's code asks `run/running` (`{project}` → `{running:
//! [{name, type, started, addresses}]}`) for the programs of a project that run, newest first.
//!
//! Before anything runs the project's unsaved files are saved, and what a type builds from the
//! project's sources is built (unless the user turned that off, see [`Executions::set_before`]):
//! the build writes to the run's own output, and one that fails is the end of the run.
//!
//! `run/build` (`{action}`, one of `build`, `rebuild`, `clean`) does that with the whole project,
//! as an execution whose summary names the `build` action: every build system that knows the
//! project (see [`crate::run_configurations::BUILD_SYSTEM_POINT`]) in turn, its commands one
//! after the other until one fails. A window builds one thing at a time (`run.build.running`).
//!
//! The configuration form offers choices: `run/choices` (`{type, key, options}`) lists those
//! of a field whose schema says `"x-choices": "provider"`, from the type's code, and
//! `run/pick` (`{kind}`: `directory` or `file`) asks the user for a path, relative to the
//! project when it is inside.
//!
//! A configuration that names an execution target (see [`crate::execution_targets`]) runs and is
//! debugged there; coverage is only measured on this computer. The page asks `run/targetTypes`,
//! `run/targets`, `run/saveTarget` (`{target, previous?}`: renaming one renames it in the
//! configurations too) and `run/deleteTarget` (`{name}`), which answer the project's targets,
//! and `run/checkTarget` (`{target}` → `{about}`).
//!
//! Stopping asks the process and what it started to end, and ends them after [`GRACE`] if
//! they have not. Starting a configuration again closes its finished executions in that window.
//! Every execution of a window stops when the window closes, and every one when the IDE quits.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::coverage::{ATTACH, Coverage, Measurer, REPORT, ReportAnswer};
use crate::debugger::{DebugSink, DebugStart, Debugger};
use crate::env_files;
use crate::execution_targets::{self, CHECK, Target, TargetType};
use crate::projects::Shell;
use crate::run_addresses::Addresses;
use crate::run_configurations::{
    self, BUILD, BuildAction, Configuration, DEBUG, LAUNCH, LOCATE, MAKE, MODULE, PLACES, PRODUCE,
    RunTypes, SDK, Starter, THREADS, TypeDef,
};
use crate::run_history::RunHistory;
use crate::run_order;
use crate::run_rules::Rules;
use crate::sessions::{Windows, from_value, lock, to_value};
use crate::test_events::{Node, Splitter, TestTree};

/// Output kept per execution, in bytes; older output is dropped.
pub const OUTPUT_LIMIT: usize = 4 * 1024 * 1024;
/// How long a stopped process may take to end before it is ended.
pub const GRACE: Duration = Duration::from_secs(3);
/// How often what runs before a run is looked at.
const BEFORE_POLL: Duration = Duration::from_millis(50);

/// Sent to a window when one of its executions changes.
pub const EXECUTION: &str = "run/execution";
/// Sent to a window with an execution's new output.
pub const OUTPUT: &str = "run/output";
/// Sent to a window when a test of one of its executions changes.
pub const TEST: &str = "run/test";
/// Sent to a window with the tests of an ended execution that pass and fail by turns.
pub const UNSTEADY: &str = "run/unsteady";
/// How long a program being debugged may take to write that it is ready.
pub const READY_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a type's code may take to say how to run a configuration: it may download what
/// the run needs first.
/// What a type's code is asked for the choices of a field.
pub const CHOICES: &str = "choices";
pub const LAUNCH_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// How a plugin's code is reached, waiting at most the given time.
pub type TimedCaller =
    dyn Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value> + Send + Sync;

/// Saves the unsaved files of the project at a folder, and tells whether to build before a run.
pub type Before = dyn Fn(&Path) -> Result<bool> + Send + Sync;

/// The text of a file, as it is edited or on disk.
pub type ReadText = dyn Fn(&Path) -> Result<String> + Send + Sync;

/// The files of the project a window shows, without dependencies and build output.
pub type ListFiles = dyn Fn(&str) -> Vec<PathBuf> + Send + Sync;

/// The module of the project at a folder that a path is in.
pub type FindModule = dyn Fn(&Path, &Path) -> Option<Value> + Send + Sync;

/// What a type's code answers when asked for a configuration's module.
#[derive(Debug, Deserialize)]
struct BuildTarget {
    module: Value,
    #[serde(default)]
    tests: bool,
}

/// What a build system's code answers when asked to build a project.
#[derive(Debug, Default, Deserialize)]
struct MakeAnswer {
    #[serde(default)]
    steps: Vec<LaunchAnswer>,
    /// Whether what it checks is the compiled project, which is then built before.
    #[serde(default)]
    compiled: bool,
}

#[derive(Debug, Deserialize)]
struct BuildParams {
    action: BuildAction,
    /// A file or folder of the module to build.
    path: Option<PathBuf>,
}

/// How a configuration is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Run,
    Debug,
    /// Measuring which lines it goes through.
    Coverage,
}

impl Mode {
    fn of(debug: bool, coverage: bool) -> Self {
        match (debug, coverage) {
            (true, _) => Self::Debug,
            (false, true) => Self::Coverage,
            (false, false) => Self::Run,
        }
    }
}

/// Whether to debug.
impl From<bool> for Mode {
    fn from(debug: bool) -> Self {
        Self::of(debug, false)
    }
}

/// What a plugin's code answers when asked to have a run measured.
#[derive(Debug, Deserialize)]
struct AttachAnswer {
    launch: LaunchAnswer,
    #[serde(default)]
    data: Value,
}

/// A run being measured: what to ask once it has ended.
#[derive(Debug)]
struct Measured {
    measurer: Measurer,
    params: Value,
    started: SystemTime,
}

/// What runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
}

impl Launch {
    /// The command line as the console shows it.
    pub fn command_line(&self) -> String {
        let whole = || std::iter::once(&self.program).chain(&self.args).collect();
        // How the agent's commands are confined would fill the console.
        crate::ai_sandbox::confined(&self.program, &self.args)
            .map_or_else(whole, |parts| parts.iter().collect::<Vec<_>>())
            .into_iter()
            .map(|part| {
                if part.is_empty() || part.contains(char::is_whitespace) || part.contains('"') {
                    format!("\"{}\"", part.replace('"', "\\\""))
                } else {
                    part.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// How a type debugs a configuration.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DebugAnswer {
    request: devforge_dap_bridge::Request,
    #[serde(default)]
    arguments: Value,
    #[serde(default)]
    launch: Option<LaunchAnswer>,
    #[serde(default)]
    wait_for: Option<String>,
    /// How long that may take, when the program is built first.
    #[serde(default)]
    wait_seconds: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LaunchAnswer {
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    cwd: Option<PathBuf>,
}

fn within(root: &Path, dir: &str) -> PathBuf {
    if dir.trim().is_empty() {
        root.to_path_buf()
    } else {
        root.join(dir.trim())
    }
}

/// What the platform's command type runs for `options`.
pub fn command_launch(root: &Path, options: &Value) -> Result<Launch> {
    let strings = |key: &str| -> Vec<String> {
        options[key]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(|i| i.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let program = options["program"].as_str().unwrap_or_default().trim();
    if program.is_empty() {
        return Err(Error::new("run.command.no-program"));
    }
    let mut env = BTreeMap::new();
    for entry in strings("environment") {
        let Some((key, value)) = entry.split_once('=') else {
            return Err(Error::new("run.command.environment-invalid").with("entry", entry));
        };
        if key.trim().is_empty() {
            return Err(Error::new("run.command.environment-invalid").with("entry", entry));
        }
        env.insert(key.trim().to_string(), value.to_string());
    }
    Ok(Launch {
        program: program.to_string(),
        args: strings("arguments"),
        cwd: within(
            root,
            options["workingDirectory"].as_str().unwrap_or_default(),
        ),
        env,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Starting,
    Running,
    Exited,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Chunk {
    stream: &'static str,
    text: String,
}

#[derive(Debug)]
struct Inner {
    phase: Phase,
    exit_code: Option<i32>,
    signal: Option<i32>,
    error: Option<Error>,
    /// Whether the user stopped it.
    stopped: bool,
    pid: Option<u32>,
    /// The configuration that runs before it, while it does.
    waiting: Option<String>,
    /// What it was started with.
    program: Option<String>,
    stdin: Option<ChildStdin>,
    output: VecDeque<Chunk>,
    size: usize,
    trimmed: bool,
}

#[derive(Debug)]
struct Execution {
    id: u64,
    window: String,
    name: String,
    kind: String,
    started: u64,
    /// How it was started.
    mode: Mode,
    /// What it does with the whole project, for one that runs no configuration.
    build: Option<BuildAction>,
    /// Whether its type can tell what its threads do.
    threads: bool,
    /// Its tests, for a type that runs tests.
    tests: Option<Mutex<Tests>>,
    /// Whether only some of the tests run.
    partial: bool,
    /// Set as a program whose coverage is measured starts.
    measured: OnceLock<Measured>,
    /// Where its program said it can be reached.
    addresses: Mutex<Addresses>,
    /// What ends the program where it runs, for one on an execution target.
    cleanup: Mutex<Option<Launch>>,
    inner: Mutex<Inner>,
}

/// The tests of an execution, and what of its output is not shown yet.
#[derive(Debug, Default)]
struct Tests {
    splitter: Splitter,
    tree: TestTree,
    /// How the output tells of tests when the program does not report them itself.
    told: Option<Told>,
}

/// The tests a program's output tells of, by the rules of its type.
#[derive(Debug)]
struct Told {
    rules: Arc<Rules>,
    /// The only file with tests, seen from the project.
    file: Option<String>,
    /// The line each stream has begun.
    begun: HashMap<&'static str, String>,
}

impl Told {
    fn events(&mut self, stream: &'static str, text: &str, end: bool) -> Vec<String> {
        let begun = self.begun.entry(stream).or_default();
        begun.push_str(text);
        let whole = if end {
            begun.len()
        } else {
            begun.rfind('\n').map_or(0, |at| at + 1)
        };
        let lines: String = begun.drain(..whole).collect();
        let events = lines.lines();
        events
            .flat_map(|line| self.rules.events_of(line, self.file.as_deref()))
            .collect()
    }
}

impl Execution {
    fn summary(&self) -> Value {
        let addresses = lock(&self.addresses).found().to_vec();
        let inner = lock(&self.inner);
        json!({
            "id": self.id,
            "name": self.name,
            "type": self.kind,
            "started": self.started,
            "debug": self.mode == Mode::Debug,
            "coverage": self.mode == Mode::Coverage,
            "tests": self.tests.is_some(),
            "threads": self.threads,
            "build": self.build,
            "state": inner.phase,
            "exitCode": inner.exit_code,
            "signal": inner.signal,
            "error": inner.error,
            "stopped": inner.stopped,
            "waiting": inner.waiting,
            "addresses": addresses,
        })
    }

    fn finished(&self) -> bool {
        matches!(lock(&self.inner).phase, Phase::Exited | Phase::Failed)
    }

    /// Keeps `text`, dropping the oldest output beyond the limit.
    fn keep(&self, stream: &'static str, text: &str) {
        let mut inner = lock(&self.inner);
        inner.size += text.len();
        inner.output.push_back(Chunk {
            stream,
            text: text.to_string(),
        });
        while inner.size > OUTPUT_LIMIT && inner.output.len() > 1 {
            if let Some(old) = inner.output.pop_front() {
                inner.size -= old.text.len();
                inner.trimmed = true;
            }
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NameParams {
    name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartParams {
    name: String,
    #[serde(default)]
    debug: bool,
    #[serde(default)]
    coverage: bool,
    /// The tests to run, by id; all when empty.
    #[serde(default)]
    tests: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HereParams {
    path: PathBuf,
    /// As edited; that of the file when left out.
    #[serde(default)]
    text: Option<String>,
    /// The cursor's line, counted from 0.
    #[serde(default)]
    line: usize,
    #[serde(default)]
    debug: bool,
    #[serde(default)]
    coverage: bool,
    /// Only a configuration of this type.
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PlacesParams {
    path: PathBuf,
    text: String,
}

/// A line that can be run, as a type's code tells it.
#[derive(Debug, Deserialize)]
struct RawPlace {
    line: usize,
    name: String,
    #[serde(default)]
    location: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct RawPlaces {
    places: Vec<RawPlace>,
}

/// A line that can be run, as the page marks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    /// Counted from 0.
    pub line: usize,
    /// The name of the configuration it makes.
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub tests: bool,
    pub debuggable: bool,
    /// Whether a plugin measures its coverage.
    pub coverable: bool,
    /// What its test runner gives as the location of what is there, if the type says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Produced {
    name: String,
    #[serde(default = "Produced::no_options")]
    options: Value,
}

impl Produced {
    fn no_options() -> Value {
        json!({})
    }
}

/// A line of a file in the project of `window`.
#[derive(Debug, Deserialize)]
struct PluginPlace {
    window: String,
    path: PathBuf,
    text: String,
    #[serde(default)]
    line: usize,
}

#[derive(Debug, Deserialize)]
struct RunningParams {
    project: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PluginStartParams {
    window: String,
    configuration: Configuration,
    #[serde(default)]
    debug: bool,
}

#[derive(Debug, Deserialize)]
struct TestParams {
    execution: u64,
    test: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocateParams {
    execution: u64,
    location: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveParams {
    configuration: Configuration,
    #[serde(default)]
    previous: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExecutionParams {
    execution: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChoicesParams {
    /// The run configuration type.
    #[serde(rename = "type")]
    kind: String,
    /// The option the choices are for.
    key: String,
    /// The configuration's options as they are being edited.
    #[serde(default)]
    options: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PickParams {
    /// `directory` or `file`.
    kind: String,
}

#[derive(Debug, Deserialize)]
struct TargetParams {
    target: Target,
    #[serde(default)]
    previous: Option<String>,
}

/// What a target's code answers when asked to run something.
#[derive(Debug, Deserialize)]
struct TargetAnswer {
    launch: LaunchAnswer,
    #[serde(default)]
    cleanup: Option<LaunchAnswer>,
}

/// How long looking at an execution target may take.
const CHECK_TIMEOUT: Duration = Duration::from_secs(60);
/// Choices a field offers at most.
const MAX_CHOICES: usize = 2_000;
/// The longest a type's code may take to list a field's choices.
const CHOICES_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a type's code may take to say what runs at a place.
const PRODUCE_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InputParams {
    execution: u64,
    text: String,
}

/// The run configuration types and the executions of every window.
pub struct Executions {
    types: Arc<RunTypes>,
    shell: Arc<dyn Shell>,
    windows: Arc<Windows>,
    caller: OnceLock<Box<TimedCaller>>,
    debugger: OnceLock<Arc<Debugger>>,
    coverage: Arc<Coverage>,
    before: OnceLock<Box<Before>>,
    modules: OnceLock<Box<FindModule>>,
    read: OnceLock<Box<ReadText>>,
    files: OnceLock<Box<ListFiles>>,
    history: OnceLock<Arc<RunHistory>>,
    executions: Mutex<BTreeMap<u64, Arc<Execution>>>,
    /// Configurations made from places of files, by project, newest first.
    temporary: Mutex<BTreeMap<PathBuf, Vec<Configuration>>>,
    next: AtomicU64,
    this: Weak<Self>,
}

impl std::fmt::Debug for Executions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Executions")
            .field("running", &lock(&self.executions).len())
            .finish_non_exhaustive()
    }
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or_default()
}

/// Asks the process `pid` and what it started to end; `force` ends them.
pub(crate) fn terminate(pid: u32, force: bool) {
    #[cfg(unix)]
    let result = Command::new("kill")
        .args([
            if force { "-KILL" } else { "-TERM" },
            "--",
            &format!("-{pid}"),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    #[cfg(windows)]
    let result = {
        let mut command = Command::new("taskkill");
        devforge_base::programs::quiet(&mut command);
        command.args(["/PID", &pid.to_string(), "/T"]);
        if force {
            command.arg("/F");
        }
        command.stdout(Stdio::null()).stderr(Stdio::null()).status()
    };
    if let Err(error) = result {
        tracing::warn!(pid, %error, "a process could not be stopped");
    }
}

impl Executions {
    pub fn new(types: Arc<RunTypes>, shell: Arc<dyn Shell>, windows: Arc<Windows>) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            types,
            coverage: Arc::new(Coverage::new(Arc::clone(&windows), Arc::clone(&shell))),
            shell,
            windows,
            caller: OnceLock::new(),
            debugger: OnceLock::new(),
            before: OnceLock::new(),
            modules: OnceLock::new(),
            read: OnceLock::new(),
            files: OnceLock::new(),
            history: OnceLock::new(),
            executions: Mutex::default(),
            temporary: Mutex::default(),
            next: AtomicU64::new(1),
            this: this.clone(),
        })
    }

    /// How plugins' code is reached (plugin, implementation, method, arguments, how long it
    /// may take); set once. A failure names the plugin it came from, whose words tell the user
    /// about it: a run asks other plugins than the one of its type, such as a build system's.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value>
        + Send
        + Sync
        + 'static,
    ) {
        let _ = self.caller.set(Box::new(
            move |plugin: &PluginId, implementation: &str, method: &str, args: &Value, timeout| {
                caller(plugin, implementation, method, args, timeout).map_err(|error| {
                    if error.param("plugin").is_some() {
                        error
                    } else {
                        error.with("plugin", plugin.as_str())
                    }
                })
            },
        ));
    }

    /// The debugger that debugs configurations; set once.
    pub fn set_debugger(&self, debugger: Arc<Debugger>) {
        let _ = self.debugger.set(debugger);
    }

    pub(crate) fn root(&self, window: &str) -> Result<PathBuf> {
        self.shell
            .project_of(window)
            .ok_or_else(|| Error::new("run.project.none"))
    }

    fn get(&self, id: u64) -> Result<Arc<Execution>> {
        lock(&self.executions)
            .get(&id)
            .cloned()
            .ok_or_else(|| Error::new("run.execution.unknown").with("execution", id))
    }

    fn announce(&self, execution: &Execution) {
        self.windows
            .notify(&execution.window, EXECUTION, execution.summary());
    }

    /// Output of `execution`'s program: event lines of its tests go to their tree, the rest
    /// to the console.
    fn output_of(&self, execution: &Execution, stream: &'static str, text: &str, end: bool) {
        let told = |tests: &&Mutex<Tests>| lock(tests).told.is_some();
        let tests = execution.tests.as_ref();
        let Some(tests) = tests.filter(|tests| stream == "stdout" || told(tests)) else {
            if !text.is_empty() {
                self.emit(execution, stream, text);
            }
            return;
        };
        let (split, changed) = {
            let mut tests = lock(tests);
            let mut split = tests.splitter.push(text);
            if end {
                let rest = tests.splitter.finish();
                split.text.push_str(&rest.text);
                split.events.extend(rest.events);
            }
            if let Some(told) = &mut tests.told {
                let events = told.events(stream, &split.text, end);
                split.events.extend(events);
            }
            let mut changed: Vec<Node> = split
                .events
                .iter()
                .filter_map(|event| tests.tree.apply(event))
                .collect();
            if end && stream == "stdout" {
                changed.extend(tests.tree.abort_running());
            }
            (split.text, changed)
        };
        if !split.is_empty() {
            self.emit(execution, stream, &split);
        }
        for node in changed {
            self.windows.notify(
                &execution.window,
                TEST,
                json!({ "execution": execution.id, "node": node }),
            );
        }
    }

    fn emit(&self, execution: &Execution, stream: &'static str, text: &str) {
        execution.keep(stream, text);
        let told =
            matches!(stream, "stdout" | "stderr") && lock(&execution.addresses).push(stream, text);
        self.windows.notify(
            &execution.window,
            OUTPUT,
            json!({ "execution": execution.id, "stream": stream, "text": text }),
        );
        if told {
            self.announce(execution);
        }
    }

    /// Starts the configuration called `name` of `window`'s project; `tests`, when not empty,
    /// are the ids of the only tests to run.
    pub fn start(
        &self,
        window: &str,
        name: &str,
        mode: impl Into<Mode>,
        tests: &[String],
    ) -> Result<Value> {
        let root = self.root(window)?;
        let configuration = self.find(&root, name)?;
        self.start_configuration(window, root, configuration, mode.into(), tests)
    }

    /// The configuration of the project at `root` called `name`, saved or temporary.
    fn find(&self, root: &Path, name: &str) -> Result<Configuration> {
        match run_configurations::find(root, name) {
            Err(error) if error.code() == "run.configuration.unknown" => self
                .temporaries(root)
                .into_iter()
                .find(|c| c.name == name)
                .ok_or(error),
            found => found,
        }
    }

    /// The temporary configurations of the project at `root`, newest first.
    pub fn temporaries(&self, root: &Path) -> Vec<Configuration> {
        lock(&self.temporary).get(root).cloned().unwrap_or_default()
    }

    /// The configurations of the project at `root`, the temporary ones with them.
    pub fn listing(&self, root: &Path) -> run_configurations::Listing {
        let mut listing = run_configurations::list(root);
        let saved: Vec<String> = listing
            .configurations
            .iter()
            .map(|c| c.name.clone())
            .collect();
        listing.temporary = self
            .temporaries(root)
            .into_iter()
            .filter(|c| !saved.contains(&c.name))
            .collect();
        listing
    }

    /// Forgets the temporary configuration called `name` of the project at `root`; whether
    /// there was one.
    fn forget_temporary(&self, root: &Path, name: &str) -> bool {
        let mut temporary = lock(&self.temporary);
        let Some(list) = temporary.get_mut(root) else {
            return false;
        };
        let before = list.len();
        list.retain(|c| c.name != name);
        before != list.len()
    }

    /// A configuration of what is at line `line` of the file at `path` (its text `text`), from
    /// the first type that makes one, or the type `kind`; `None` when none does.
    pub fn produce(
        &self,
        root: &Path,
        path: &Path,
        text: &str,
        line: usize,
        kind: Option<&str>,
    ) -> Result<Option<Configuration>> {
        let params = json!({ "project": root, "path": path, "text": text, "line": line });
        let mut defs = self.types.producers_for(path);
        let ruled = defs.iter().any(|d| matches!(d.starter, Starter::Rules(_)));
        if self.caller.get().is_none() && !ruled {
            return Err(Error::new("run.unavailable"));
        }
        defs.retain(|def| kind.is_none_or(|kind| kind == def.id));
        Ok(defs
            .iter()
            .find_map(|def| self.made_by(def, PRODUCE, &params)))
    }

    /// Asks the code of `def`, or its rules, `method`.
    fn ask(&self, def: &TypeDef, method: &str, params: &Value, timeout: Duration) -> Result<Value> {
        let unavailable = || Error::new("run.unavailable");
        match &def.starter {
            Starter::Code { implementation } => {
                let caller = self.caller.get().ok_or_else(unavailable)?;
                caller(&def.plugin, implementation, method, params, timeout)
            }
            Starter::Rules(rules) => rules.answer(method, params),
            Starter::Command | Starter::Group => Err(unavailable()),
        }
    }

    /// The configuration the code of `def` makes when asked `method`; none when there is nothing
    /// of its kind, or it fails.
    pub(crate) fn made_by(
        &self,
        def: &TypeDef,
        method: &str,
        params: &Value,
    ) -> Option<Configuration> {
        let answer = match self.ask(def, method, params, PRODUCE_TIMEOUT) {
            Ok(Value::Null) => return None,
            Ok(answer) => answer,
            Err(error) => {
                tracing::warn!(kind = %def.id, %error, "a type could not say what runs here");
                return None;
            }
        };
        match serde_json::from_value::<Produced>(answer) {
            Ok(produced) if !produced.name.trim().is_empty() => {
                let configuration = Configuration {
                    name: produced.name,
                    kind: def.id.clone(),
                    options: produced.options,
                    ..Configuration::default()
                };
                if self.types.check(&configuration).is_ok() {
                    return Some(configuration);
                }
                tracing::warn!(kind = %def.id, "a produced configuration does not suit its type");
            }
            _ => tracing::warn!(kind = %def.id, "a type answered with no configuration"),
        }
        None
    }

    /// The lines of the file at `path` (its text `text`) that can be run, in order; tests before
    /// other types on one line, and none of a type another there stands in for. A type that
    /// fails is left out.
    pub fn places(&self, window: &str, path: &Path, text: &str) -> Result<Vec<Place>> {
        let defs = self.types.placers(path);
        if defs.is_empty() {
            return Ok(Vec::new());
        }
        let root = self.root(window)?;
        let params = json!({ "project": root, "path": path, "text": text });
        let mut found: Vec<Place> = Vec::new();
        // The lines and types that another type stands in for.
        let mut taken: Vec<(usize, String)> = Vec::new();
        for def in defs {
            let coverable = self.types.measurer_of(&def.id).is_some();
            let debuggable = self.debuggable(&def);
            let answer = self
                .ask(&def, PLACES, &params, PRODUCE_TIMEOUT)
                .and_then(from_value::<RawPlaces>);
            match answer {
                Ok(answer) => found.extend(answer.places.into_iter().map(|place| Place {
                    line: {
                        let instead = def.instead_of.iter().cloned();
                        taken.extend(instead.map(|kind| (place.line, kind)));
                        place.line
                    },
                    name: place.name,
                    kind: def.id.clone(),
                    tests: def.tests,
                    debuggable,
                    coverable,
                    location: place.location,
                })),
                Err(error) => {
                    tracing::warn!(kind = %def.id, %error, "a type could not say which lines run")
                }
            }
        }
        found.retain(|place| {
            !taken
                .iter()
                .any(|(line, kind)| *line == place.line && *kind == place.kind)
        });
        found.sort_by_key(|place| place.line);
        Ok(found)
    }

    /// Runs what is at line `line` of the file at `path`: a saved
    /// configuration of the same type and options if there is one, else the configuration
    /// made, kept as temporary. Answers `{configuration, execution}`, the configuration's name.
    pub fn start_here(
        &self,
        window: &str,
        path: &Path,
        text: &str,
        line: usize,
        kind: Option<&str>,
        mode: impl Into<Mode>,
    ) -> Result<Value> {
        let root = self.root(window)?;
        let (line, around) = match kind {
            Some(_) => (line, None),
            None => self.around(window, path, text, line),
        };
        let made = self
            .produce(&root, path, text, line, kind.or(around.as_deref()))?
            .ok_or_else(|| Error::new("run.here.nothing"))?;
        self.start_made(window, made, mode.into())
    }

    /// Runs the configuration `made` of a place, or the saved one it is.
    pub(crate) fn start_made(
        &self,
        window: &str,
        made: Configuration,
        mode: Mode,
    ) -> Result<Value> {
        let root = self.root(window)?;
        let saved = run_configurations::list(&root)
            .configurations
            .into_iter()
            .find(|c| c.kind == made.kind && c.options == made.options);
        let configuration = match saved {
            Some(saved) => saved,
            None => {
                self.keep_temporary(&root, &made);
                made
            }
        };
        let name = configuration.name.clone();
        let execution = self.start_configuration(window, root, configuration, mode, &[])?;
        Ok(json!({ "configuration": name, "execution": execution }))
    }

    /// Keeps `made` as a temporary configuration of the project at `root`, the oldest making way.
    fn keep_temporary(&self, root: &Path, made: &Configuration) {
        let mut temporary = lock(&self.temporary);
        let list = temporary.entry(root.to_path_buf()).or_default();
        list.retain(|c| c.name != made.name);
        list.insert(0, made.clone());
        list.truncate(run_configurations::TEMPORARY_LIMIT);
    }

    /// Runs `configuration` in `window`, keeping it as temporary so that it can be run again.
    pub fn start_temporary(&self, window: &str, configuration: Configuration) -> Result<Value> {
        let root = self.root(window)?;
        self.keep_temporary(&root, &configuration);
        self.start_configuration(window, root, configuration, Mode::Run, &[])
    }

    /// What a plugin's code asks: `run/start {window, configuration: {name, type, options},
    /// debug?}` runs a configuration of one of the plugin's own types (`type` is its id within
    /// the plugin) in `window` without saving it, such as a goal a tool window offers.
    /// `run/running` tells which programs run. `run/places {window, path, text}` tells which lines
    /// of a file run, whichever plugin runs them, and `run/here {window, path, text, line}` runs
    /// one, as a click beside the line does.
    pub fn plugin_request(&self, plugin: &PluginId, method: &str, params: Value) -> Result<Value> {
        if method == "run/running" {
            let RunningParams { project } = from_value(params)?;
            return Ok(self.running(&project));
        }
        if method == "run/places" {
            let place: PluginPlace = from_value(params)?;
            return to_value(&self.places(&place.window, &place.path, &place.text)?);
        }
        if method == "run/here" {
            let PluginPlace {
                window,
                path,
                text,
                line,
            } = from_value(params)?;
            return self.start_here(&window, &path, &text, line, None, Mode::Run);
        }
        if method != "run/start" {
            return Err(Error::new("process.rpc.method-not-found").with("method", method));
        }
        let params: PluginStartParams = from_value(params)?;
        let mut configuration = params.configuration;
        if !configuration.kind.contains('/') {
            configuration.kind = format!("{plugin}/{}", configuration.kind);
        }
        let def = self.types.get(&configuration.kind).ok_or_else(|| {
            Error::new("run.type.unknown").with("type", configuration.kind.clone())
        })?;
        if &def.plugin != plugin {
            return Err(Error::new("run.type.not-own").with("type", configuration.kind.clone()));
        }
        let root = self.root(&params.window)?;
        self.start_configuration(
            &params.window,
            root,
            configuration,
            params.debug.into(),
            &[],
        )
    }

    fn start_configuration(
        &self,
        window: &str,
        root: PathBuf,
        configuration: Configuration,
        mode: Mode,
        tests: &[String],
    ) -> Result<Value> {
        let started = self.start_all(window, &root, configuration, mode, tests)?;
        let last = started.into_iter().next_back();
        let (_, summary) = last.ok_or_else(|| Error::new("run.group.empty"))?;
        Ok(summary)
    }

    /// Starts `configuration`, or what it names when it is a group: each with how it was as it
    /// started. Of a group, what cannot be started in `mode` just runs.
    fn start_all(
        &self,
        window: &str,
        root: &Path,
        configuration: Configuration,
        mode: Mode,
        tests: &[String],
    ) -> Result<Vec<(Arc<Execution>, Value)>> {
        self.types.check(&configuration)?;
        let lookup = |name: &str| self.find(root, name);
        run_order::check(&configuration, &lookup)?;
        if !run_order::is_group(&configuration) {
            self.check_sdk(root, &configuration)?;
            let started = self.start_one(window, root.to_path_buf(), configuration, mode, tests)?;
            return Ok(vec![started]);
        }
        let members = run_order::members(configuration, &lookup)?;
        // Nothing starts when one of them cannot.
        let modes = members
            .iter()
            .map(|member| Ok(self.mode_of(&self.types.check(member)?, member, mode)))
            .collect::<Result<Vec<Mode>>>()?;
        for member in &members {
            self.check_sdk(root, member)?;
        }
        members
            .into_iter()
            .zip(modes)
            .map(|(member, mode)| self.start_one(window, root.to_path_buf(), member, mode, &[]))
            .collect()
    }

    /// Fails when `configuration` needs an SDK that is not there.
    fn check_sdk(&self, root: &Path, configuration: &Configuration) -> Result<()> {
        let def = self.types.check(configuration)?;
        // Elsewhere it runs with what is there.
        let (Some(kind), Starter::Code { implementation }, None, Some(caller)) = (
            &def.sdk,
            &def.starter,
            &configuration.target,
            self.caller.get(),
        ) else {
            return Ok(());
        };
        let params = json!({ "project": root, "configuration": configuration });
        let asked = caller(&def.plugin, implementation, SDK, &params, PRODUCE_TIMEOUT);
        let Err(error) = asked else {
            return Ok(());
        };
        // A plugin that does not work says so when it is asked how to start.
        if error.code().starts_with("plugin.") || error.code().starts_with("process.") {
            tracing::warn!(kind = %def.id, %error, "a type could not say whether its SDK is there");
            return Ok(());
        }
        Err(if error.param("sdk").is_some() {
            error
        } else {
            error.with("sdk", kind.clone())
        })
    }

    /// `mode` when `configuration`, of type `def`, can be started so, else [`Mode::Run`].
    fn mode_of(&self, def: &TypeDef, configuration: &Configuration, mode: Mode) -> Mode {
        let can = match mode {
            Mode::Run => true,
            Mode::Debug => def.debugger.as_ref().is_some_and(|kind| {
                let debugger = self.debugger.get();
                debugger.is_some_and(|debugger| debugger.can_debug(kind))
            }),
            Mode::Coverage => {
                configuration.target.is_none() && self.types.measurer_of(&def.id).is_some()
            }
        };
        if can { mode } else { Mode::Run }
    }

    /// Runs what `configuration` names to run before it, one after the other; `false` when the
    /// user stopped `execution` meanwhile.
    fn run_before(
        &self,
        root: &Path,
        configuration: &Configuration,
        execution: &Arc<Execution>,
    ) -> Result<bool> {
        for name in &configuration.before {
            lock(&execution.inner).waiting = Some(name.clone());
            self.announce(execution);
            let first = self.find(root, name)?;
            let started = self.start_all(&execution.window, root, first, Mode::Run, &[])?;
            while !started.iter().all(|(first, _)| first.finished()) {
                if lock(&execution.inner).stopped {
                    for (first, _) in &started {
                        self.stop_execution(first, GRACE);
                    }
                    break;
                }
                std::thread::sleep(BEFORE_POLL);
            }
            if lock(&execution.inner).stopped {
                break;
            }
            let failed = started
                .iter()
                .find(|(first, _)| lock(&first.inner).exit_code != Some(0));
            if let Some((failed, _)) = failed {
                lock(&execution.inner).waiting = None;
                return Err(Error::new("run.before.failed").with("name", failed.name.clone()));
            }
        }
        let mut inner = lock(&execution.inner);
        inner.waiting = None;
        Ok(!inner.stopped)
    }

    fn start_one(
        &self,
        window: &str,
        root: PathBuf,
        configuration: Configuration,
        mode: Mode,
        tests: &[String],
    ) -> Result<(Arc<Execution>, Value)> {
        let def = self.types.check(&configuration)?;
        // What runs elsewhere can only be debugged.
        let mode = if def.attaches && mode == Mode::Run {
            Mode::Debug
        } else {
            mode
        };
        let only: Vec<String> = if def.tests {
            tests.to_vec()
        } else {
            Vec::new()
        };
        if mode == Mode::Coverage && configuration.target.is_some() {
            return Err(Error::new("run.target.coverage"));
        }
        let measurer = if mode == Mode::Coverage {
            let found = self.types.measurer_of(&def.id);
            Some(found.ok_or_else(|| {
                Error::new("run.coverage.unsupported").with("type", def.id.clone())
            })?)
        } else {
            None
        };
        let debugger = if mode == Mode::Debug {
            let kind = def
                .debugger
                .clone()
                .ok_or_else(|| Error::new("run.debug.unsupported").with("type", def.id.clone()))?;
            let debugger = self
                .debugger
                .get()
                .cloned()
                .ok_or_else(|| Error::new("debug.unavailable"))?;
            if !debugger.can_debug(&kind) {
                return Err(Error::new("debug.adapter.none").with("type", kind));
            }
            Some((debugger, kind))
        } else {
            None
        };
        let execution = self.open(
            window,
            &configuration,
            mode,
            def.tests,
            !only.is_empty(),
            None,
        );
        if let (Starter::Rules(rules), Some(tests)) = (&def.starter, &execution.tests)
            && rules.reports()
        {
            let file = configuration.options["file"].as_str();
            lock(tests).told = Some(Told {
                rules: Arc::clone(rules),
                file: file.filter(|f| !f.is_empty()).map(str::to_string),
                begun: HashMap::new(),
            });
        }
        let summary = execution.summary();
        self.announce(&execution);
        let this = self
            .this
            .upgrade()
            .ok_or_else(|| Error::new("run.unavailable"))?;
        let begun = Arc::clone(&execution);
        let started = std::thread::Builder::new()
            .name("run-start".into())
            .spawn(move || {
                let ready = this.prepare(&root, &def, &configuration, &execution);
                let outcome = match debugger {
                    _ if !matches!(ready, Ok(true)) => ready.map(|_| ()),
                    Some((debugger, kind)) => this.debug(
                        &root,
                        &def,
                        &configuration,
                        &only,
                        &execution,
                        &debugger,
                        kind,
                    ),
                    None => this
                        .launch(&root, &def, &configuration, &only)
                        .and_then(|launch| {
                            this.on_target(&root, &configuration, launch, None, &execution)
                        })
                        .and_then(|launch| match measurer {
                            Some(measurer) => {
                                this.measure(&root, &configuration, launch, measurer, &execution)
                            }
                            None => Ok(launch),
                        })
                        .and_then(|launch| this.spawn(&execution, &launch)),
                };
                if let Err(error) = outcome {
                    this.fail(&execution, error);
                }
            });
        if let Err(error) = started {
            return Err(Error::new("run.start.failed").with("reason", error.to_string()));
        }
        Ok((begun, summary))
    }

    /// How programs of the type `kind` write where they listen.
    fn address_patterns(&self, kind: &str) -> Vec<regex::Regex> {
        let patterns = self.types.get(kind).map(|def| def.addresses);
        patterns
            .into_iter()
            .flatten()
            .filter_map(|pattern| crate::run_addresses::compile(&pattern).ok())
            .collect()
    }

    /// The programs that run in the windows of the project at `project`, newest first.
    fn running(&self, project: &Path) -> Value {
        let mut found: Vec<Arc<Execution>> = lock(&self.executions)
            .values()
            .filter(|e| e.build.is_none() && lock(&e.inner).phase == Phase::Running)
            .cloned()
            .collect();
        found.retain(|e| self.root(&e.window).is_ok_and(|root| root == project));
        found.sort_by_key(|e| std::cmp::Reverse(e.id));
        let running: Vec<Value> = found
            .iter()
            .map(|e| {
                json!({
                    "name": e.name,
                    "type": e.kind,
                    "started": e.started,
                    "addresses": lock(&e.addresses).found(),
                })
            })
            .collect();
        json!({ "running": running })
    }

    /// A new execution of `window`, starting; the finished ones of its name make way.
    fn open(
        &self,
        window: &str,
        configuration: &Configuration,
        mode: Mode,
        tests: bool,
        partial: bool,
        build: Option<BuildAction>,
    ) -> Arc<Execution> {
        let execution = Arc::new(Execution {
            id: self.next.fetch_add(1, Ordering::Relaxed),
            window: window.to_string(),
            name: configuration.name.clone(),
            kind: configuration.kind.clone(),
            started: now_millis(),
            mode,
            build,
            threads: build.is_none()
                && configuration.target.is_none()
                && self
                    .types
                    .get(&configuration.kind)
                    .is_some_and(|d| d.threads),
            tests: tests.then(Mutex::default),
            partial,
            measured: OnceLock::new(),
            addresses: Mutex::new(Addresses::new(self.address_patterns(&configuration.kind))),
            cleanup: Mutex::default(),
            inner: Mutex::new(Inner {
                phase: Phase::Starting,
                exit_code: None,
                signal: None,
                error: None,
                stopped: false,
                pid: None,
                waiting: None,
                program: None,
                stdin: None,
                output: VecDeque::new(),
                size: 0,
                trimmed: false,
            }),
        });
        let mut executions = lock(&self.executions);
        executions.retain(|_, e| !(e.window == window && e.name == execution.name && e.finished()));
        executions.insert(execution.id, Arc::clone(&execution));
        execution
    }

    fn fail(&self, execution: &Execution, error: Error) {
        {
            let mut inner = lock(&execution.inner);
            inner.phase = Phase::Failed;
            inner.waiting = None;
            inner.error = Some(error);
        }
        self.announce(execution);
    }

    /// Does `action` with the whole project of `window`, or with the module `path` is in;
    /// answers the execution.
    pub fn make(&self, window: &str, action: BuildAction, path: Option<&Path>) -> Result<Value> {
        let root = self.root(window)?;
        let module = if action == BuildAction::Module {
            let found = path.and_then(|path| self.modules.get()?(&root, path));
            Some(found.ok_or_else(|| Error::new("run.build.no-module"))?)
        } else {
            None
        };
        let building = lock(&self.executions)
            .values()
            .any(|e| e.window == window && e.build.is_some() && !e.finished());
        if building {
            return Err(Error::new("run.build.running"));
        }
        let this = self
            .this
            .upgrade()
            .ok_or_else(|| Error::new("run.unavailable"))?;
        // No configuration has a name with a line end.
        let configuration = Configuration {
            name: "\nbuild".into(),
            kind: "platform/build".into(),
            options: Value::Null,
            ..Configuration::default()
        };
        let execution = self.open(
            window,
            &configuration,
            Mode::Run,
            false,
            false,
            Some(action),
        );
        let summary = execution.summary();
        self.announce(&execution);
        let running = Arc::clone(&execution);
        let started =
            std::thread::Builder::new()
                .name("run-build".into())
                .spawn(
                    move || match this.make_all(&root, action, module, &running) {
                        Ok(()) => {
                            {
                                let mut inner = lock(&running.inner);
                                inner.phase = Phase::Exited;
                                inner.exit_code = (!inner.stopped).then_some(0);
                            }
                            this.announce(&running);
                        }
                        Err(error) => this.fail(&running, error),
                    },
                );
        if let Err(error) = started {
            let error = Error::new("run.start.failed").with("reason", error.to_string());
            self.fail(&execution, error.clone());
            return Err(error);
        }
        Ok(summary)
    }

    /// Runs what the build systems answer for `action`, to the end or until the user stops it.
    fn make_all(
        &self,
        root: &Path,
        action: BuildAction,
        module: Option<Value>,
        execution: &Arc<Execution>,
    ) -> Result<()> {
        if let Some(before) = self.before.get() {
            before(root)?;
        }
        let (steps, compiled) = match module {
            Some(module) => {
                let target = BuildTarget {
                    module,
                    tests: true,
                };
                let step = self.module_launch(root, &target)?;
                (step.into_iter().collect(), false)
            }
            None => self.steps(root, action)?,
        };
        let checks = action == BuildAction::Check;
        if steps.is_empty() {
            return Err(Error::new(if checks {
                "run.check.nothing"
            } else {
                "run.build.nothing"
            }));
        }
        let builds = if checks && compiled {
            self.steps(root, BuildAction::Build)?.0
        } else {
            Vec::new()
        };
        lock(&execution.inner).phase = Phase::Running;
        self.announce(execution);
        for launch in &builds {
            if lock(&execution.inner).stopped {
                return Ok(());
            }
            self.build(execution, launch)?;
        }
        // One tool that cannot check does not keep the others from it.
        let mut failed = None;
        for launch in &steps {
            if lock(&execution.inner).stopped {
                break;
            }
            match self.build(execution, launch) {
                Err(_) if checks => failed = Some(Error::new("run.check.failed")),
                other => other?,
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// The steps of `action` for the project at `root`, of every plugin that does it, and
    /// whether one of them needs the project compiled.
    fn steps(&self, root: &Path, action: BuildAction) -> Result<(Vec<Launch>, bool)> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("run.unavailable"))?;
        let params = json!({ "project": root, "action": action });
        let mut launches = Vec::new();
        let mut compiled = false;
        for system in self.types.build_systems_for(action) {
            let answer = caller(
                &system.plugin,
                &system.implementation,
                MAKE,
                &params,
                LAUNCH_TIMEOUT,
            )?;
            let answer: Option<MakeAnswer> = serde_json::from_value(answer).map_err(|e| {
                Error::new("run.build.invalid")
                    .with("plugin", system.plugin.as_str())
                    .with("reason", e.to_string())
            })?;
            let answer = answer.unwrap_or_default();
            compiled |= answer.compiled && !answer.steps.is_empty();
            for step in answer.steps {
                launches.push(to_launch(&system.plugin, root, step)?);
            }
        }
        Ok((launches, compiled))
    }

    /// How the text of a file is read, and which files a window's project has; set once.
    pub fn set_files(
        &self,
        read: impl Fn(&Path) -> Result<String> + Send + Sync + 'static,
        files: impl Fn(&str) -> Vec<PathBuf> + Send + Sync + 'static,
    ) {
        let _ = self.read.set(Box::new(read));
        let _ = self.files.set(Box::new(files));
    }

    pub(crate) fn text_of(&self, path: &Path) -> Result<String> {
        let read = self
            .read
            .get()
            .ok_or_else(|| Error::new("run.unavailable"))?;
        read(path)
    }

    pub(crate) fn files_of(&self, window: &str) -> Vec<PathBuf> {
        self.files
            .get()
            .map_or_else(Vec::new, |files| files(window))
    }

    pub(crate) fn types(&self) -> &RunTypes {
        &self.types
    }

    /// Whether configurations of `def` can be debugged.
    pub(crate) fn debuggable(&self, def: &TypeDef) -> bool {
        def.debugger
            .as_deref()
            .zip(self.debugger.get())
            .is_some_and(|(kind, debugger)| debugger.can_debug(kind))
    }

    /// How the module (an entity of the project model) a path of a project is in is found; set
    /// once.
    pub fn set_modules(
        &self,
        modules: impl Fn(&Path, &Path) -> Option<Value> + Send + Sync + 'static,
    ) {
        let _ = self.modules.set(Box::new(modules));
    }

    /// Where what runs leave behind is kept for the next time a project is opened; set once.
    pub fn set_history(&self, history: Arc<RunHistory>) {
        self.coverage.set_history(Arc::clone(&history));
        let _ = self.history.set(history);
    }

    /// Keeps how the tests of `execution`, which has ended, did.
    fn keep_tests(&self, execution: &Execution) {
        let (Some(tests), Some(history)) = (&execution.tests, self.history.get()) else {
            return;
        };
        let nodes = lock(tests).tree.nodes().to_vec();
        let Some(root) = self.shell.project_of(&execution.window) else {
            return;
        };
        if nodes.is_empty() {
            return;
        }
        if let Err(error) = history.keep_tests(&root, &execution.name, execution.partial, &nodes) {
            tracing::warn!(%error, "the results of tests are not kept");
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(0));
        let unsteady = history
            .add_ends(&root, now, &nodes)
            .and_then(|()| history.unsteady(&root, &nodes));
        match unsteady {
            Ok(tests) => {
                self.windows.notify(
                    &execution.window,
                    UNSTEADY,
                    json!({ "execution": execution.id, "tests": tests }),
                );
            }
            Err(error) => tracing::warn!(%error, "how tests ended is not kept"),
        }
    }

    /// What runs before each run.
    pub fn set_before(&self, before: impl Fn(&Path) -> Result<bool> + Send + Sync + 'static) {
        let _ = self.before.set(Box::new(before));
    }

    /// Saves what is unsaved and builds what `configuration` runs; `false` when the user stopped
    /// the run meanwhile, which has then ended.
    fn prepare(
        &self,
        root: &Path,
        def: &TypeDef,
        configuration: &Configuration,
        execution: &Arc<Execution>,
    ) -> Result<bool> {
        let go_on = self.run_before(root, configuration, execution)?;
        let build = go_on && self.before.get().map_or(Ok(true), |before| before(root))?;
        if build && let Some(launch) = self.build_launch(root, def, configuration)? {
            self.build(execution, &launch)?;
        }
        {
            let mut inner = lock(&execution.inner);
            if !inner.stopped {
                return Ok(true);
            }
            inner.phase = Phase::Exited;
        }
        self.announce(execution);
        Ok(false)
    }

    /// The command that builds what `configuration` runs, if there is something to build.
    fn build_launch(
        &self,
        root: &Path,
        def: &TypeDef,
        configuration: &Configuration,
    ) -> Result<Option<Launch>> {
        let (Starter::Code { implementation }, true, Some(caller)) =
            (&def.starter, def.builds, self.caller.get())
        else {
            return Ok(None);
        };
        let params = Self::arguments(root, configuration, &[]);
        let target = caller(&def.plugin, implementation, MODULE, &params, LAUNCH_TIMEOUT)
            .and_then(from_value::<Option<BuildTarget>>);
        let target = match target {
            Ok(Some(target)) => target,
            Ok(None) => return Ok(None),
            // `launch` tells the user what is wrong with the configuration.
            Err(error) => {
                tracing::warn!(kind = %def.id, %error, "what to build before a run is not known");
                return Ok(None);
            }
        };
        self.module_launch(root, &target)
    }

    /// The command that builds the module `target` names, if a build system knows it.
    fn module_launch(&self, root: &Path, target: &BuildTarget) -> Result<Option<Launch>> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("run.unavailable"))?;
        let Some(system) = self.types.build_system_of(&target.module) else {
            return Ok(None);
        };
        let params = json!({ "project": root, "module": target.module, "tests": target.tests });
        let answer = caller(
            &system.plugin,
            &system.implementation,
            BUILD,
            &params,
            LAUNCH_TIMEOUT,
        )?;
        let answer: Option<LaunchAnswer> = serde_json::from_value(answer).map_err(|e| {
            Error::new("run.build.invalid")
                .with("plugin", system.plugin.as_str())
                .with("reason", e.to_string())
        })?;
        answer
            .map(|answer| to_launch(&system.plugin, root, answer))
            .transpose()
    }

    /// Runs the build `launch` to its end, its output going to `execution`'s; fails when the
    /// build does, unless the user stopped it.
    fn build(&self, execution: &Arc<Execution>, launch: &Launch) -> Result<()> {
        let mut child = self.command(execution, launch, Stdio::null())?;
        let stopped = {
            let mut inner = lock(&execution.inner);
            inner.pid = Some(child.id());
            inner.stopped
        };
        if stopped {
            terminate(child.id(), true);
        }
        let (out, err) = (child.stdout.take(), child.stderr.take());
        std::thread::scope(|scope| {
            scope.spawn(|| self.copy(execution, "stdout", out));
            scope.spawn(|| self.copy(execution, "stderr", err));
        });
        let status = child.wait();
        let stopped = {
            let mut inner = lock(&execution.inner);
            inner.pid = None;
            inner.stopped
        };
        let status =
            status.map_err(|e| Error::new("run.wait.failed").with("reason", e.to_string()))?;
        if stopped || status.success() {
            Ok(())
        } else {
            Err(Error::new("run.build.failed"))
        }
    }

    /// Sends the lines of `source` as `stream` until it ends.
    fn copy(&self, execution: &Execution, stream: &'static str, source: Option<impl Read>) {
        let Some(source) = source else {
            return;
        };
        let mut source = BufReader::new(source);
        let mut line = Vec::new();
        while matches!(source.read_until(b'\n', &mut line), Ok(count) if count > 0) {
            self.emit(execution, stream, &String::from_utf8_lossy(&line));
            line.clear();
        }
    }

    /// What the type's code is asked about `configuration`: with `tests`, the ids of the only
    /// tests to run, when there are any.
    fn arguments(root: &Path, configuration: &Configuration, tests: &[String]) -> Value {
        let mut told = configuration.clone();
        // The platform's own business.
        told.before.clear();
        told.env_files.clear();
        let mut arguments = json!({ "project": root, "configuration": told });
        if !tests.is_empty() {
            arguments["tests"] = json!(tests);
        }
        arguments
    }

    /// What runs for `configuration`, of type `def`, in the project at `root`.
    fn launch(
        &self,
        root: &Path,
        def: &TypeDef,
        configuration: &Configuration,
        tests: &[String],
    ) -> Result<Launch> {
        let mut launch = self.launch_of(root, def, configuration, tests)?;
        add_missing(
            &mut launch.env,
            &env_files::read(root, &configuration.env_files)?,
        );
        Ok(launch)
    }

    /// [`Self::launch`] without the variables of files.
    fn launch_of(
        &self,
        root: &Path,
        def: &TypeDef,
        configuration: &Configuration,
        tests: &[String],
    ) -> Result<Launch> {
        match &def.starter {
            // It is opened before.
            Starter::Group => Err(Error::new("run.unavailable")),
            Starter::Command => command_launch(root, &configuration.options),
            Starter::Code { .. } | Starter::Rules(_) => {
                let params = Self::arguments(root, configuration, tests);
                let answer = self.ask(def, LAUNCH, &params, LAUNCH_TIMEOUT)?;
                let answer: LaunchAnswer = serde_json::from_value(answer).map_err(|e| {
                    Error::new("run.launch.invalid")
                        .with("plugin", def.plugin.as_str())
                        .with("reason", e.to_string())
                })?;
                to_launch(&def.plugin, root, answer)
            }
        }
    }

    /// What to start here to have `launch` run on the target `configuration` names, which is
    /// `launch` itself without one. A debugger will connect to `port` of this computer.
    fn on_target(
        &self,
        root: &Path,
        configuration: &Configuration,
        launch: Launch,
        port: Option<u64>,
        execution: &Execution,
    ) -> Result<Launch> {
        let Some(name) = &configuration.target else {
            return Ok(launch);
        };
        let target = execution_targets::find(root, name)?;
        let mut params = json!({ "launch": {
            "command": launch.program,
            "args": launch.args,
            "env": launch.env,
            "cwd": launch.cwd,
        } });
        if let Some(port) = port {
            params["debug"] = json!(port);
        }
        let (plugin, answer) = self.ask_target(root, &target, LAUNCH, params, LAUNCH_TIMEOUT)?;
        let answer: TargetAnswer = serde_json::from_value(answer).map_err(|e| {
            Error::new("run.launch.invalid")
                .with("plugin", plugin.as_str())
                .with("reason", e.to_string())
        })?;
        if let Some(cleanup) = answer.cleanup {
            *lock(&execution.cleanup) = Some(to_launch(&plugin, root, cleanup)?);
        }
        to_launch(&plugin, root, answer.launch)
    }

    /// Asks the code of the type of `target` `method`: the plugin and what it answers.
    fn ask_target(
        &self,
        root: &Path,
        target: &Target,
        method: &str,
        mut params: Value,
        timeout: Duration,
    ) -> Result<(PluginId, Value)> {
        let types = self.types.target_types();
        let def = types.into_iter().find(|def| def.id == target.kind);
        let def = def.ok_or_else(|| {
            Error::new("run.target.type-unknown").with("type", target.kind.clone())
        })?;
        devforge_settings::validate(&def.schema, &target.options).map_err(|e| {
            Error::new("run.target.invalid")
                .with("name", target.name.clone())
                .caused_by(e)
        })?;
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("run.unavailable"))?;
        params["project"] = json!(root);
        params["target"] = json!(target);
        let answer = caller(&def.plugin, &def.implementation, method, &params, timeout)?;
        Ok((def.plugin, answer))
    }

    /// Ends what may still run of `execution` on its target, without waiting for it.
    fn clean(execution: &Execution) -> Option<Child> {
        let cleanup = lock(&execution.cleanup).take()?;
        let mut command = Command::new(&cleanup.program);
        devforge_base::programs::on_search_path(&mut command)
            .args(&cleanup.args)
            .current_dir(&cleanup.cwd)
            .envs(&cleanup.env)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .inspect_err(|error| tracing::warn!(%error, "a run may go on where it ran"))
            .ok()
    }

    /// The execution targets of the project at `root`, as the page asks for them.
    fn targets(root: &Path) -> Result<Value> {
        Ok(json!({ "targets": execution_targets::list(root)? }))
    }

    /// Stores `target` in place of `previous`, which the configurations then name so too.
    fn save_target(&self, root: &Path, target: &Target, previous: Option<&str>) -> Result<()> {
        execution_targets::save(root, target, previous)?;
        let Some(previous) = previous.filter(|name| *name != target.name) else {
            return Ok(());
        };
        for mut configuration in run_configurations::list(root).configurations {
            if configuration.target.as_deref() == Some(previous) {
                configuration.target = Some(target.name.clone());
                run_configurations::save(root, &configuration, None)?;
            }
        }
        Ok(())
    }

    /// Debugs `configuration` as `execution`: starts its program if it has one, waits until
    /// it is ready, then the session.
    #[allow(clippy::too_many_arguments)]
    fn debug(
        &self,
        root: &Path,
        def: &TypeDef,
        configuration: &Configuration,
        tests: &[String],
        execution: &Arc<Execution>,
        debugger: &Arc<Debugger>,
        kind: String,
    ) -> Result<()> {
        let Starter::Code { implementation } = &def.starter else {
            return Err(Error::new("run.debug.unsupported").with("type", def.id.clone()));
        };
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("run.unavailable"))?;
        let answer = caller(
            &def.plugin,
            implementation,
            DEBUG,
            &Self::arguments(root, configuration, tests),
            LAUNCH_TIMEOUT,
        )?;
        let mut answer: DebugAnswer = serde_json::from_value(answer).map_err(|e| {
            Error::new("run.debug.invalid")
                .with("plugin", def.plugin.as_str())
                .with("reason", e.to_string())
        })?;
        let variables = env_files::read(root, &configuration.env_files)?;
        match &mut answer.launch {
            Some(launch) => add_missing(&mut launch.env, &variables),
            None => add_missing_arguments(&mut answer.arguments["env"], &variables),
        }
        let owns_process = answer.launch.is_some();
        if let Some(launch) = answer.launch {
            let launch = to_launch(&def.plugin, root, launch)?;
            let port = answer.arguments["port"].as_u64();
            let launch = self.on_target(root, configuration, launch, port, execution)?;
            self.spawn(execution, &launch)?;
            if let Some(text) = answer.wait_for.as_deref().filter(|t| !t.is_empty()) {
                // Elsewhere what it runs in may have to be fetched first.
                let usual = match configuration.target {
                    Some(_) => LAUNCH_TIMEOUT,
                    None => READY_TIMEOUT,
                };
                let own = answer.wait_seconds.map(Duration::from_secs);
                let timeout = own.map_or(usual, |own| own.max(usual));
                self.wait_for(execution, text, timeout)?;
            }
        }
        let sink = Arc::new(ExecutionSink {
            executions: self.this.clone(),
            execution: Arc::clone(execution),
            owns_process,
        });
        let start = DebugStart {
            kind,
            request: answer.request,
            arguments: answer.arguments,
        };
        if let Err(error) = debugger.start(
            &execution.window,
            execution.id,
            &execution.name,
            root,
            start,
            sink,
        ) {
            if owns_process {
                // The program waits for a debugger that will not come.
                self.stop_execution(execution, Duration::ZERO);
                lock(&execution.inner).error = Some(error.clone());
                self.announce(execution);
                return Ok(());
            }
            return Err(error);
        }
        if !owns_process {
            let stopped = {
                let mut inner = lock(&execution.inner);
                if inner.phase == Phase::Starting {
                    inner.phase = Phase::Running;
                }
                inner.stopped
            };
            self.announce(execution);
            if stopped {
                debugger.stop_later(execution.id);
            }
        }
        Ok(())
    }

    /// Waits until `execution` has written `text`; fails when it ends first or takes longer
    /// than `timeout`.
    fn wait_for(&self, execution: &Execution, text: &str, timeout: Duration) -> Result<()> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            {
                let inner = lock(&execution.inner);
                let written: String = inner.output.iter().map(|c| c.text.as_str()).collect();
                if written.contains(text) {
                    return Ok(());
                }
                if matches!(inner.phase, Phase::Exited | Phase::Failed) || inner.stopped {
                    return Err(Error::new("run.debug.ended"));
                }
            }
            if std::time::Instant::now() >= deadline {
                return Err(Error::new("run.debug.not-ready").with("text", text));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Starts `launch`, showing its command line in `execution`'s output.
    fn command(&self, execution: &Execution, launch: &Launch, stdin: Stdio) -> Result<Child> {
        let mut command = Command::new(&launch.program);
        devforge_base::programs::give(&mut command, &launch.args);
        devforge_base::programs::on_search_path(&mut command)
            .current_dir(&launch.cwd)
            .envs(&launch.env)
            .stdin(stdin)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Its own group, so stopping it reaches what it starts.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        self.emit(
            execution,
            "command",
            &format!("{}\n", launch.command_line()),
        );
        command.spawn().map_err(|e| {
            Error::new("run.start.failed")
                .with("program", launch.program.clone())
                .with("directory", launch.cwd.display().to_string())
                .with("reason", e.to_string())
        })
    }

    /// `launch` as `measurer` has it run, to measure which lines it goes through.
    fn measure(
        &self,
        root: &Path,
        configuration: &Configuration,
        launch: Launch,
        measurer: Measurer,
        execution: &Execution,
    ) -> Result<Launch> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("run.unavailable"))?;
        let mut params = json!({ "project": root, "configuration": configuration });
        params["launch"] = json!({
            "command": launch.program,
            "args": launch.args,
            "env": launch.env,
            "cwd": launch.cwd,
        });
        let answer = caller(
            &measurer.plugin,
            &measurer.implementation,
            ATTACH,
            &params,
            LAUNCH_TIMEOUT,
        )?;
        let answer: AttachAnswer = serde_json::from_value(answer).map_err(|e| {
            Error::new("run.coverage.invalid")
                .with("plugin", measurer.plugin.as_str())
                .with("reason", e.to_string())
        })?;
        let launch = to_launch(&measurer.plugin, root, answer.launch)?;
        let params =
            json!({ "project": root, "configuration": configuration, "data": answer.data });
        let _ = execution.measured.set(Measured {
            measurer,
            params,
            started: SystemTime::now(),
        });
        Ok(launch)
    }

    /// Asks which lines `execution`, which has ended, went through, if that was measured.
    fn measured(&self, execution: &Execution) {
        let (Some(measured), Some(caller)) = (execution.measured.get(), self.caller.get()) else {
            return;
        };
        let measurer = &measured.measurer;
        let files = caller(
            &measurer.plugin,
            &measurer.implementation,
            REPORT,
            &measured.params,
            LAUNCH_TIMEOUT,
        )
        .and_then(|answer| {
            serde_json::from_value::<ReportAnswer>(answer).map_err(|e| {
                Error::new("run.coverage.invalid")
                    .with("plugin", measurer.plugin.as_str())
                    .with("reason", e.to_string())
            })
        })
        .map(|answer| answer.files)
        .inspect_err(|error| tracing::warn!(%error, "the coverage of a run is not known"));
        // Its window may have closed meanwhile.
        if lock(&self.executions).contains_key(&execution.id) {
            let (window, name) = (&execution.window, &execution.name);
            self.coverage
                .take(window, execution.id, name, measured.started, files);
        }
    }

    fn spawn(&self, execution: &Arc<Execution>, launch: &Launch) -> Result<()> {
        let mut child = self.command(execution, launch, Stdio::piped())?;
        let readers = [
            child
                .stdout
                .take()
                .map(|out| self.read(execution, "stdout", out)),
            child
                .stderr
                .take()
                .map(|err| self.read(execution, "stderr", err)),
        ];
        let stopped_early = {
            let mut inner = lock(&execution.inner);
            inner.phase = Phase::Running;
            inner.pid = Some(child.id());
            inner.program = Some(launch.program.clone());
            inner.stdin = child.stdin.take();
            inner.stopped
        };
        self.announce(execution);
        if stopped_early {
            terminate(child.id(), true);
        }
        self.wait(
            execution,
            child,
            readers.into_iter().flatten().flatten().collect(),
        );
        Ok(())
    }

    /// Reads `source` on a thread of its own, sending what comes as `stream`.
    fn read(
        &self,
        execution: &Arc<Execution>,
        stream: &'static str,
        mut source: impl Read + Send + 'static,
    ) -> Option<std::thread::JoinHandle<()>> {
        let (this, execution) = (self.this.upgrade()?, Arc::clone(execution));
        std::thread::Builder::new()
            .name("run-output".into())
            .spawn(move || {
                let mut buffer = [0u8; 16 * 1024];
                // Bytes of a character a read cut in two.
                let mut pending: Vec<u8> = Vec::new();
                loop {
                    let count = match source.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(count) => count,
                    };
                    pending.extend_from_slice(&buffer[..count]);
                    let whole = match std::str::from_utf8(&pending) {
                        Ok(_) => pending.len(),
                        Err(e) if e.error_len().is_none() => e.valid_up_to(),
                        Err(_) => pending.len(),
                    };
                    if whole == 0 {
                        continue;
                    }
                    let text = String::from_utf8_lossy(&pending[..whole]).into_owned();
                    pending.drain(..whole);
                    this.output_of(&execution, stream, &text, false);
                }
                this.output_of(&execution, stream, &String::from_utf8_lossy(&pending), true);
            })
            .ok()
    }

    /// Waits on a thread of its own for `child` to end and its output to be read.
    fn wait(
        &self,
        execution: &Arc<Execution>,
        mut child: Child,
        readers: Vec<std::thread::JoinHandle<()>>,
    ) {
        let Some(this) = self.this.upgrade() else {
            return;
        };
        let execution = Arc::clone(execution);
        let waited = std::thread::Builder::new()
            .name("run-wait".into())
            .spawn(move || {
                let status = child.wait();
                for reader in readers {
                    let _ = reader.join();
                }
                {
                    let mut inner = lock(&execution.inner);
                    inner.phase = Phase::Exited;
                    inner.stdin = None;
                    inner.pid = None;
                    if execution.mode == Mode::Debug
                        && let Some(debugger) = this.debugger.get()
                    {
                        debugger.stop_later(execution.id);
                    }
                    match status {
                        Ok(status) => {
                            inner.exit_code = status.code();
                            #[cfg(unix)]
                            {
                                inner.signal =
                                    std::os::unix::process::ExitStatusExt::signal(&status);
                            }
                        }
                        Err(error) => {
                            inner.error = Some(
                                Error::new("run.wait.failed").with("reason", error.to_string()),
                            );
                        }
                    }
                }
                this.announce(&execution);
                if let Some(mut cleanup) = Self::clean(&execution) {
                    let _ = cleanup.wait();
                }
                this.keep_tests(&execution);
                this.measured(&execution);
            });
        if let Err(error) = waited {
            tracing::warn!(%error, "an execution is not followed");
        }
    }

    /// Stops execution `id`: asks first, then ends it after [`GRACE`].
    pub fn stop(&self, id: u64) -> Result<()> {
        let execution = self.get(id)?;
        self.stop_execution(&execution, GRACE);
        Ok(())
    }

    fn stop_execution(&self, execution: &Arc<Execution>, grace: Duration) {
        if execution.mode == Mode::Debug
            && let Some(debugger) = self.debugger.get()
        {
            debugger.stop_later(execution.id);
        }
        let pid = {
            let mut inner = lock(&execution.inner);
            if matches!(inner.phase, Phase::Exited | Phase::Failed) {
                return;
            }
            inner.stopped = true;
            inner.pid
        };
        // One still starting is ended as soon as it runs.
        let Some(pid) = pid else {
            return;
        };
        if grace.is_zero() {
            terminate(pid, true);
            return;
        }
        terminate(pid, false);
        let execution = Arc::clone(execution);
        let _ = std::thread::Builder::new()
            .name("run-stop".into())
            .spawn(move || {
                let deadline = std::time::Instant::now() + grace;
                while std::time::Instant::now() < deadline {
                    if execution.finished() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                if !execution.finished() {
                    terminate(pid, true);
                }
            });
    }

    /// Types `text` into execution `id`'s standard input.
    pub fn input(&self, id: u64, text: &str) -> Result<()> {
        let execution = self.get(id)?;
        let mut inner = lock(&execution.inner);
        let stdin = inner
            .stdin
            .as_mut()
            .ok_or_else(|| Error::new("run.input.closed"))?;
        stdin
            .write_all(text.as_bytes())
            .and_then(|()| stdin.flush())
            .map_err(|e| Error::new("run.input.failed").with("reason", e.to_string()))
    }

    /// Forgets execution `id`, stopping it first.
    pub fn close(&self, id: u64) -> Result<()> {
        let execution = self.get(id)?;
        self.stop_execution(&execution, GRACE);
        lock(&self.executions).remove(&id);
        Ok(())
    }

    /// The executions of `window`, oldest first.
    pub fn list(&self, window: &str) -> Vec<Value> {
        lock(&self.executions)
            .values()
            .filter(|e| e.window == window)
            .map(|e| e.summary())
            .collect()
    }

    /// The tests of execution `id`, in the order they started: `{nodes}`.
    pub fn tests(&self, id: u64) -> Result<Value> {
        let execution = self.get(id)?;
        let nodes: Vec<Node> = execution
            .tests
            .as_ref()
            .map(|tests| lock(tests).tree.nodes().to_vec())
            .unwrap_or_default();
        let history = self.history.get();
        let root = self.shell.project_of(&execution.window);
        let unsteady = match (history, root) {
            (Some(history), Some(root)) => history.unsteady(&root, &nodes)?,
            _ => Vec::new(),
        };
        Ok(json!({ "nodes": nodes, "unsteady": unsteady }))
    }

    /// How the test `test` of execution `id` ended, in this run and before.
    fn test_ends(&self, id: u64, test: &str) -> Result<Value> {
        let execution = self.get(id)?;
        let node = execution.tests.as_ref().and_then(|tests| {
            let tests = lock(tests);
            tests.tree.nodes().iter().find(|n| n.id == test).cloned()
        });
        let root = self.shell.project_of(&execution.window);
        let (Some(history), Some(root), Some(node)) = (self.history.get(), root, node) else {
            return Ok(json!([]));
        };
        Ok(json!(history.ends(&root, &node)?))
    }

    /// Where the test at `location`, as execution `id`'s program reported it, is written:
    /// `{path, line?}`, asked of the execution's type.
    pub fn locate(&self, id: u64, location: &Value) -> Result<Value> {
        let execution = self.get(id)?;
        let def = self
            .types
            .get(&execution.kind)
            .ok_or_else(|| Error::new("run.type.unknown").with("type", execution.kind.clone()))?;
        if !def.tests {
            return Err(Error::new("run.locate.unsupported").with("type", def.id.clone()));
        }
        self.ask(
            &def,
            LOCATE,
            &json!({ "project": self.root(&execution.window)?, "location": location }),
            Duration::from_secs(30),
        )
    }

    /// What the threads of execution `id` do, as its type's code tells: `{text, deadlock?}`.
    pub fn threads(&self, id: u64) -> Result<Value> {
        let execution = self.get(id)?;
        let def = self
            .types
            .get(&execution.kind)
            .filter(|_| execution.threads);
        let Some((def, Starter::Code { implementation })) = def.as_ref().map(|d| (d, &d.starter))
        else {
            return Err(Error::new("run.threads.unsupported").with("type", execution.kind.clone()));
        };
        let (pid, program) = {
            let inner = lock(&execution.inner);
            (inner.pid, inner.program.clone())
        };
        let pid = pid.ok_or_else(|| Error::new("run.threads.not-running"))?;
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("run.unavailable"))?;
        caller(
            &def.plugin,
            implementation,
            THREADS,
            &json!({ "project": self.root(&execution.window)?, "pid": pid, "program": program }),
            Duration::from_secs(30),
        )
    }

    /// The output kept of execution `id`: `{chunks: [{stream, text}], trimmed}`.
    pub fn output(&self, id: u64) -> Result<Value> {
        let execution = self.get(id)?;
        let inner = lock(&execution.inner);
        Ok(json!({ "chunks": inner.output, "trimmed": inner.trimmed }))
    }

    /// Ends every execution of `window` and forgets them.
    pub fn window_closed(&self, window: &str) {
        let gone: Vec<Arc<Execution>> = {
            let mut executions = lock(&self.executions);
            let ids: Vec<u64> = executions
                .values()
                .filter(|e| e.window == window)
                .map(|e| e.id)
                .collect();
            ids.iter().filter_map(|id| executions.remove(id)).collect()
        };
        for execution in gone {
            self.stop_execution(&execution, Duration::ZERO);
        }
        self.coverage.window_closed(window);
    }

    /// Ends every execution, as the IDE quits.
    pub fn stop_all(&self) {
        let all: Vec<Arc<Execution>> = lock(&self.executions).values().cloned().collect();
        for execution in all {
            self.stop_execution(&execution, Duration::ZERO);
            // The IDE will not be there when it has ended.
            Self::clean(&execution);
        }
    }

    /// The choices the field `key` of a configuration of type `kind` offers, from the type's
    /// code (`choices` with `{project, key, options}` → `{choices: [{value, label?, detail?}]}`)
    /// when the field's schema says `"x-choices": "provider"`; none otherwise.
    pub fn choices(&self, window: &str, kind: &str, key: &str, options: &Value) -> Result<Value> {
        let def = self
            .types
            .get(kind)
            .ok_or_else(|| Error::new("run.type-unknown").with("type", kind))?;
        if def.starter == Starter::Group {
            let listing = self.listing(&self.root(window)?);
            let choices = listing.configurations.iter().map(|configuration| {
                json!({ "value": configuration.name, "label": null, "detail": null })
            });
            return Ok(choices.collect());
        }
        let provided = def.schema["properties"][key]["x-choices"] == "provider";
        let Starter::Code { implementation } = &def.starter else {
            return Ok(json!([]));
        };
        if !provided {
            return Ok(json!([]));
        }
        let root = self.root(window)?;
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("run.unavailable"))?;
        let answer = caller(
            &def.plugin,
            implementation,
            CHOICES,
            &json!({ "project": root, "key": key, "options": options }),
            CHOICES_TIMEOUT,
        )?;
        let mut choices: Vec<Value> = answer["choices"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|choice| choice["value"].as_str().is_some_and(|v| !v.is_empty()))
            .map(|choice| {
                json!({
                    "value": choice["value"],
                    "label": choice.get("label").filter(|l| l.is_string()),
                    "detail": choice.get("detail").filter(|d| d.is_string()),
                })
            })
            .collect();
        choices.truncate(MAX_CHOICES);
        Ok(Value::Array(choices))
    }

    /// Lets the user pick a folder or a file for a field: its path relative to the project of
    /// `window` when it is inside, else absolute; null when they cancel.
    pub fn pick(&self, window: &str, kind: &str) -> Result<Value> {
        let root = self.root(window)?;
        let picked = match kind {
            "directory" => self.shell.pick_folder(),
            "file" => self.shell.pick_file(Some(&root)),
            _ => return Err(Error::new("run.pick.invalid").with("kind", kind)),
        };
        Ok(match picked {
            None => Value::Null,
            Some(path) => {
                let shown = match path.strip_prefix(&root) {
                    Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
                    Err(_) => path.display().to_string(),
                };
                json!(shown)
            }
        })
    }

    /// Adds the `run/*` methods for `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        self.coverage.serve(window, router)?;
        let this = Arc::clone(self);
        router.request("run/types", move |_params, _context| {
            let debugger = this.debugger.get();
            let types = this
                .types
                .list()
                .into_iter()
                .map(|mut info| {
                    let debuggable = info["debugger"]
                        .as_str()
                        .zip(debugger)
                        .is_some_and(|(kind, debugger)| debugger.can_debug(kind));
                    info["debuggable"] = json!(debuggable);
                    let measurer = info["id"]
                        .as_str()
                        .and_then(|id| this.types.measurer_of(id));
                    info["coverable"] = json!(measurer.is_some());
                    info["measurer"] = json!(measurer.map(|m| m.plugin));
                    info
                })
                .collect();
            Ok(Value::Array(types))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/configurations", move |_params, _context| {
            to_value(&this.listing(&this.root(&label)?))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/save", move |params, _context| {
            let params: SaveParams = from_value(params)?;
            let root = this.root(&label)?;
            this.types.check(&params.configuration)?;
            let previous = params.previous.as_deref();
            run_configurations::save(&root, &params.configuration, previous)?;
            if let Some(previous) = previous.filter(|name| *name != params.configuration.name) {
                for mut other in run_configurations::list(&root).configurations {
                    if run_order::rename(&mut other, previous, &params.configuration.name) {
                        run_configurations::save(&root, &other, None)?;
                    }
                }
            }
            // Saving a temporary configuration keeps it.
            this.forget_temporary(
                &root,
                params
                    .previous
                    .as_deref()
                    .unwrap_or(&params.configuration.name),
            );
            to_value(&this.listing(&root))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/delete", move |params, _context| {
            let params: NameParams = from_value(params)?;
            let root = this.root(&label)?;
            if !this.forget_temporary(&root, &params.name) {
                run_configurations::delete(&root, &params.name)?;
            }
            to_value(&this.listing(&root))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/envFiles", move |_params, _context| {
            to_value(&env_files::find(&this.root(&label)?))
        })?;
        let this = Arc::clone(self);
        router.request("run/targetTypes", move |_params, _context| {
            let types = this.types.target_types();
            Ok(types.iter().map(TargetType::info).collect())
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/targets", move |_params, _context| {
            Self::targets(&this.root(&label)?)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/saveTarget", move |params, _context| {
            let params: TargetParams = from_value(params)?;
            let root = this.root(&label)?;
            this.save_target(&root, &params.target, params.previous.as_deref())?;
            Self::targets(&root)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/deleteTarget", move |params, _context| {
            let params: NameParams = from_value(params)?;
            let root = this.root(&label)?;
            execution_targets::delete(&root, &params.name)?;
            Self::targets(&root)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/checkTarget", move |params, _context| {
            let params: TargetParams = from_value(params)?;
            let root = this.root(&label)?;
            let asked = this.ask_target(&root, &params.target, CHECK, json!({}), CHECK_TIMEOUT);
            Ok(json!({ "about": asked?.1["about"].as_str().unwrap_or_default() }))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/start", move |params, _context| {
            let params: StartParams = from_value(params)?;
            let mode = Mode::of(params.debug, params.coverage);
            this.start(&label, &params.name, mode, &params.tests)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/startHere", move |params, _context| {
            let params: HereParams = from_value(params)?;
            let mode = Mode::of(params.debug, params.coverage);
            let kind = params.kind.as_deref();
            let text = match params.text {
                Some(text) => text,
                None if params.path.is_dir() => {
                    let made = this
                        .produce_folder(&label, &params.path, kind)?
                        .ok_or_else(|| Error::new("run.here.nothing"))?;
                    return this.start_made(&label, made, mode);
                }
                None => this.text_of(&params.path)?,
            };
            this.start_here(&label, &params.path, &text, params.line, kind, mode)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/items", move |params, _context| {
            crate::run_items::serve(&this, &label, params)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/places", move |params, _context| {
            let params: PlacesParams = from_value(params)?;
            to_value(&this.places(&label, &params.path, &params.text)?)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/pastTests", move |_params, _context| {
            let history = this.history.get();
            let runs = history.map(|history| history.tests(&this.root(&label)?));
            Ok(Value::Array(runs.transpose()?.unwrap_or_default()))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/build", move |params, _context| {
            let params: BuildParams = from_value(params)?;
            this.make(&label, params.action, params.path.as_deref())
        })?;
        let this = Arc::clone(self);
        router.request("run/tests", move |params, _context| {
            let params: ExecutionParams = from_value(params)?;
            this.tests(params.execution)
        })?;
        let this = Arc::clone(self);
        router.request("run/testEnds", move |params, _context| {
            let params: TestParams = from_value(params)?;
            this.test_ends(params.execution, &params.test)
        })?;
        let this = Arc::clone(self);
        router.request("run/locate", move |params, _context| {
            let params: LocateParams = from_value(params)?;
            this.locate(params.execution, &params.location)
        })?;
        let this = Arc::clone(self);
        router.request("run/threads", move |params, _context| {
            let params: ExecutionParams = from_value(params)?;
            this.threads(params.execution)
        })?;
        let this = Arc::clone(self);
        router.request("run/stop", move |params, _context| {
            let params: ExecutionParams = from_value(params)?;
            this.stop(params.execution)?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("run/input", move |params, _context| {
            let params: InputParams = from_value(params)?;
            this.input(params.execution, &params.text)?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("run/close", move |params, _context| {
            let params: ExecutionParams = from_value(params)?;
            this.close(params.execution)?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/executions", move |_params, _context| {
            Ok(Value::Array(this.list(&label)))
        })?;
        let this = Arc::clone(self);
        router.request("run/output", move |params, _context| {
            let params: ExecutionParams = from_value(params)?;
            this.output(params.execution)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/choices", move |params, _context| {
            let params: ChoicesParams = from_value(params)?;
            this.choices(&label, &params.kind, &params.key, &params.options)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("run/pick", move |params, _context| {
            let params: PickParams = from_value(params)?;
            this.pick(&label, &params.kind)
        })?;
        Ok(())
    }
}

/// Adds to `env` those of `variables` it does not set itself.
fn add_missing(env: &mut BTreeMap<String, String>, variables: &BTreeMap<String, String>) {
    for (name, value) in variables {
        env.entry(name.clone()).or_insert_with(|| value.clone());
    }
}

/// [`add_missing`] for the `env` of a debug adapter's arguments: an object, or a list of
/// `NAME=value`.
fn add_missing_arguments(env: &mut Value, variables: &BTreeMap<String, String>) {
    if variables.is_empty() {
        return;
    }
    if let Value::Array(entries) = env {
        for (name, value) in variables {
            let start = format!("{name}=");
            let set = |entry: &Value| entry.as_str().is_some_and(|e| e.starts_with(&start));
            if !entries.iter().any(set) {
                entries.push(json!(format!("{start}{value}")));
            }
        }
        return;
    }
    if env.is_null() {
        *env = json!({});
    }
    if let Value::Object(entries) = env {
        for (name, value) in variables {
            entries.entry(name.clone()).or_insert_with(|| json!(value));
        }
    }
}

/// The launch `answer` of a type's code, in the project at `root`.
fn to_launch(plugin: &PluginId, root: &Path, answer: LaunchAnswer) -> Result<Launch> {
    if answer.command.trim().is_empty() {
        return Err(Error::new("run.launch.invalid")
            .with("plugin", plugin.as_str())
            .with("reason", "no command"));
    }
    Ok(Launch {
        program: answer.command,
        args: answer.args,
        cwd: answer
            .cwd
            .map_or_else(|| root.to_path_buf(), |cwd| root.join(cwd)),
        env: answer.env,
    })
}

/// A debug session's output and end, for its execution.
struct ExecutionSink {
    executions: Weak<Executions>,
    execution: Arc<Execution>,
    /// Whether the execution has a process of its own, whose end is its end.
    owns_process: bool,
}

impl DebugSink for ExecutionSink {
    fn output(&self, stream: &'static str, text: &str) {
        if let Some(executions) = self.executions.upgrade() {
            executions.emit(&self.execution, stream, text);
        }
    }

    fn ended(&self, exit_code: Option<i64>) {
        if self.owns_process {
            return;
        }
        {
            let mut inner = lock(&self.execution.inner);
            if matches!(inner.phase, Phase::Exited | Phase::Failed) {
                return;
            }
            inner.phase = Phase::Exited;
            inner.exit_code = exit_code.and_then(|code| i32::try_from(code).ok());
        }
        if let Some(executions) = self.executions.upgrade() {
            executions.announce(&self.execution);
        }
    }
}

#[cfg(test)]
#[path = "executions_test.rs"]
mod tests;
