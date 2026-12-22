//! Debugging: the debug adapters plugins declare, the user's breakpoints and the debug sessions
//! of windows.
//!
//! A plugin declares an adapter by contributing to [`DEBUG_ADAPTER_POINT`]:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.debugAdapter"]]
//! id = "sample"
//! type = "sample"        # what run configuration types name as their `debugger`
//! # A program of the plugin's package, which its `process` permission names…
//! command = "bin/{target}/sample-adapter{exe}"
//! args = []
//! # …or the plugin's code, asked `adapter` (`{project, type}`) for `{command, args?, env?,
//! # cwd?}` (`command` an absolute path) or `{host, port}` of an adapter that listens.
//! # impl = "adapter"
//! ```
//!
//! The code may take up to [`ADAPTER_TIMEOUT`] to answer: an adapter may need a language
//! server, which may need downloading and starting first.
//!
//! A configuration is debugged as it is run (see [`crate::executions`]), its execution
//! becoming a debug session of the same id. The adapter's output goes to the execution's
//! console; the window hears `debug/session` (the session's summary) whenever its state
//! changes, `debug/threads` (`{session}`) and `debug/breakpoints` (`{path}`) when what the
//! adapter made of a file's breakpoints changes. It asks `debug/sessions`, `debug/threads`,
//! `debug/stack`, `debug/scopes`, `debug/variables`, `debug/evaluate`, `debug/resume`,
//! `debug/pause` and `debug/step`.
//!
//! Breakpoints are the user's, per project, in the application database (ADR-007): the page
//! lists them with `debug/breakpoints` and sets a file's with `debug/setBreakpoints` (`{path,
//! breakpoints}`), which reach the project's running sessions at once. Lines are 1-based.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::time::Duration;

use devforge_base::{Error, PluginId, Result};
use devforge_dap_bridge::{
    AdapterCommand, AdapterOptions, Breakpoint, BreakpointState, Connection, Request, Session,
    SessionEvent, SessionListener, SessionOptions, State, Step,
};
use devforge_plugin_manifest::Manifest;
use devforge_protocol::Router;
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::projects::Shell;
use crate::sessions::{Windows, from_value, lock, to_value};

/// The platform's extension point for debug adapters.
pub const DEBUG_ADAPTER_POINT: &str = "org.devlive.devforge.platform.debugAdapter";
/// The method of a plugin's code that says how to reach its adapter.
pub const ADAPTER: &str = "adapter";
/// How long a plugin's code may take to answer [`ADAPTER`].
pub const ADAPTER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);
/// Sent to a window when one of its sessions changes: the session's summary.
pub const SESSION: &str = "debug/session";
/// Sent to a window when a session's threads change: `{session}`.
pub const THREADS: &str = "debug/threads";
/// Sent to a window when its project's breakpoints, or what an adapter made of them, change:
/// `{path}`.
pub const BREAKPOINTS: &str = "debug/breakpoints";
/// How long an adapter may take to be reached and to start debugging.
pub const START_TIMEOUT: Duration = Duration::from_secs(120);

const NAMESPACE: &str = "debugger";

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE breakpoints (
              project TEXT NOT NULL,
              path    TEXT NOT NULL,
              items   TEXT NOT NULL,
              PRIMARY KEY (project, path)
          );",
}];

/// How an adapter is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterLaunch {
    /// A program of the plugin's package.
    Program { program: PathBuf, args: Vec<String> },
    /// What the plugin's code says.
    Code { implementation: String },
}

/// One debug adapter, as its plugin's manifest declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterDef {
    pub plugin: PluginId,
    pub id: String,
    /// The debugger type it serves, such as `java`.
    pub kind: String,
    pub launch: AdapterLaunch,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AdapterPayload {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default, rename = "impl")]
    implementation: Option<String>,
}

fn invalid(plugin: &PluginId, reason: impl Into<String>) -> Error {
    Error::new("plugin.contribution.invalid")
        .with("plugin", plugin.as_str())
        .with("contribution", DEBUG_ADAPTER_POINT)
        .with("reason", reason.into())
}

/// A debug adapter extension of the plugin installed at `location`.
pub fn adapter_def(manifest: &Manifest, location: &Path, payload: &Value) -> Result<AdapterDef> {
    let plugin = manifest.id();
    let parsed: AdapterPayload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(plugin, e.to_string()))?;
    if parsed.id.is_empty() || parsed.kind.trim().is_empty() {
        return Err(invalid(plugin, "id and type must not be empty"));
    }
    let launch = match (parsed.command, parsed.implementation) {
        (Some(command), None) => {
            let grant = format!("@plugin:{command}");
            if !manifest.permissions.process.contains(&grant) {
                return Err(Error::new("plugin.debug-adapter.not-permitted")
                    .with("plugin", plugin.as_str())
                    .with("command", command));
            }
            let program = devforge_process_host::resolve_entry(location, &command)
                .map_err(|e| invalid(plugin, "command").caused_by(e))?;
            AdapterLaunch::Program {
                program,
                args: parsed.args,
            }
        }
        (None, Some(implementation)) if parsed.args.is_empty() => {
            AdapterLaunch::Code { implementation }
        }
        _ => {
            return Err(invalid(
                plugin,
                "exactly one of command (with args) and impl",
            ));
        }
    };
    Ok(AdapterDef {
        plugin: plugin.clone(),
        id: parsed.id,
        kind: parsed.kind.trim().to_string(),
        launch,
    })
}

/// The debug adapters plugins declare.
#[derive(Debug, Default)]
pub struct DebugAdapters {
    defs: RwLock<Vec<AdapterDef>>,
}

impl DebugAdapters {
    pub fn add(&self, def: AdapterDef) {
        let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
        defs.retain(|d| !(d.plugin == def.plugin && d.id == def.id));
        defs.push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.defs
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.plugin != plugin);
    }

    /// The adapter of debugger type `kind`: the first declared.
    pub fn for_kind(&self, kind: &str) -> Option<AdapterDef> {
        self.defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|d| d.kind == kind)
            .cloned()
    }
}

/// A breakpoint as the user set it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserBreakpoint {
    /// 1-based.
    pub line: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_message: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

impl UserBreakpoint {
    fn for_adapter(&self) -> Breakpoint {
        let given = |text: &Option<String>| text.clone().filter(|t| !t.trim().is_empty());
        Breakpoint {
            line: self.line,
            condition: given(&self.condition),
            log_message: given(&self.log_message),
            hit_condition: None,
        }
    }
}

/// What the adapters are told of a file's breakpoints: the enabled ones.
fn enabled(list: &[UserBreakpoint]) -> Vec<Breakpoint> {
    list.iter()
        .filter(|b| b.enabled)
        .map(UserBreakpoint::for_adapter)
        .collect()
}

/// A session's start: which adapter type and what it is asked.
#[derive(Debug, Clone)]
pub struct DebugStart {
    pub kind: String,
    pub request: Request,
    pub arguments: Value,
}

/// Where a session's output and end go: its execution.
pub trait DebugSink: Send + Sync {
    /// `stream` is `stdout`, `stderr` or `console`.
    fn output(&self, stream: &'static str, text: &str);
    fn ended(&self, exit_code: Option<i64>);
}

/// A session of a window.
struct Live {
    id: u64,
    window: String,
    root: PathBuf,
    name: String,
    session: OnceLock<Arc<Session>>,
    /// Held while its state is told to the window.
    announcing: Mutex<()>,
}

impl Live {
    fn summary(&self) -> Value {
        let Some(session) = self.session.get() else {
            return json!({ "id": self.id, "name": self.name, "state": State::Starting });
        };
        let capabilities = session.capabilities();
        json!({
            "id": self.id,
            "name": self.name,
            "state": session.state(),
            "stopped": session.stopped(),
            "exitCode": session.exit_code(),
            "canPause": true,
            "exceptionFilters": capabilities["exceptionBreakpointFilters"],
        })
    }
}

/// How a plugin's code is reached: (plugin, implementation, method, arguments).
pub type Caller = dyn Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync;

/// Breakpoints by file.
type Files = BTreeMap<String, Vec<UserBreakpoint>>;

/// The debugger: adapters, breakpoints and sessions.
pub struct Debugger {
    adapters: Arc<DebugAdapters>,
    store: Arc<Store>,
    shell: Arc<dyn Shell>,
    windows: Arc<Windows>,
    caller: OnceLock<Box<Caller>>,
    sessions: Mutex<BTreeMap<u64, Arc<Live>>>,
    this: Weak<Self>,
}

impl std::fmt::Debug for Debugger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Debugger")
            .field("sessions", &lock(&self.sessions).len())
            .finish_non_exhaustive()
    }
}

/// Hears a session for the debugger.
struct Relay {
    debugger: Weak<Debugger>,
    live: Arc<Live>,
    sink: Arc<dyn DebugSink>,
}

impl SessionListener for Relay {
    fn on(&self, event: SessionEvent) {
        let Some(debugger) = self.debugger.upgrade() else {
            return;
        };
        let live = &self.live;
        match event {
            SessionEvent::State => debugger.announce(live),
            SessionEvent::Output { category, text } => {
                let stream = match category.as_str() {
                    "stdout" => "stdout",
                    "stderr" => "stderr",
                    _ => "console",
                };
                self.sink.output(stream, &text);
            }
            SessionEvent::Breakpoints { path } => {
                debugger.windows.notify(
                    &live.window,
                    BREAKPOINTS,
                    json!({ "path": path.display().to_string() }),
                );
            }
            SessionEvent::Threads => {
                debugger
                    .windows
                    .notify(&live.window, THREADS, json!({ "session": live.id }));
            }
            SessionEvent::Ended { exit_code } => {
                lock(&debugger.sessions).remove(&live.id);
                debugger.announce(live);
                self.sink.ended(exit_code);
            }
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetParams {
    path: String,
    breakpoints: Vec<UserBreakpoint>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionParams {
    session: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadParams {
    session: u64,
    thread: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StackParams {
    session: u64,
    thread: i64,
    #[serde(default)]
    levels: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FrameParams {
    session: u64,
    frame: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReferenceParams {
    session: u64,
    reference: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvaluateParams {
    session: u64,
    expression: String,
    #[serde(default)]
    frame: Option<i64>,
    #[serde(default)]
    context: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StepParams {
    session: u64,
    thread: i64,
    step: Step,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AdapterAnswer {
    #[serde(default)]
    command: Option<PathBuf>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    cwd: Option<PathBuf>,
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    port: Option<u16>,
}

impl Debugger {
    pub fn new(
        adapters: Arc<DebugAdapters>,
        store: Arc<Store>,
        shell: Arc<dyn Shell>,
        windows: Arc<Windows>,
    ) -> Result<Arc<Self>> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Arc::new_cyclic(|this| Self {
            adapters,
            store,
            shell,
            windows,
            caller: OnceLock::new(),
            sessions: Mutex::default(),
            this: this.clone(),
        }))
    }

    /// How plugins' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    /// Whether an adapter debugs `kind`.
    pub fn can_debug(&self, kind: &str) -> bool {
        self.adapters.for_kind(kind).is_some()
    }

    fn announce(&self, live: &Live) {
        // One at a time: an older summary must not arrive after a newer one.
        let _turn = lock(&live.announcing);
        self.windows.notify(&live.window, SESSION, live.summary());
    }

    fn project(&self, window: &str) -> Result<PathBuf> {
        self.shell
            .project_of(window)
            .ok_or_else(|| Error::new("run.project.none"))
    }

    // Breakpoints.

    fn key(root: &Path) -> String {
        root.display().to_string()
    }

    /// The breakpoints of the project at `root`, by file.
    pub fn breakpoints(&self, root: &Path) -> Result<Files> {
        let project = Self::key(root);
        self.store.with(|db| {
            let mut statement = db
                .prepare("SELECT path, items FROM breakpoints WHERE project = ?1")
                .map_err(|e| sql_error(&e))?;
            let rows = statement
                .query_map(params![project], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(|e| sql_error(&e))?;
            let mut files = Files::new();
            for row in rows {
                let (path, items) = row.map_err(|e| sql_error(&e))?;
                match serde_json::from_str::<Vec<UserBreakpoint>>(&items) {
                    Ok(list) => {
                        files.insert(path, list);
                    }
                    Err(error) => {
                        tracing::warn!(%error, path, "unreadable breakpoints were left out");
                    }
                }
            }
            Ok(files)
        })
    }

    /// Replaces the breakpoints of `path` in the project at `root` and tells its sessions.
    pub fn set_breakpoints(&self, root: &Path, path: &str, list: &[UserBreakpoint]) -> Result<()> {
        let mut list = list.to_vec();
        list.sort_by_key(|b| b.line);
        list.dedup_by_key(|b| b.line);
        let project = Self::key(root);
        let items = serde_json::to_string(&list)
            .map_err(|e| Error::new("debug.breakpoints.invalid").with("reason", e.to_string()))?;
        self.store.with(|db| {
            if list.is_empty() {
                db.execute(
                    "DELETE FROM breakpoints WHERE project = ?1 AND path = ?2",
                    params![project, path],
                )
            } else {
                db.execute(
                    "INSERT INTO breakpoints (project, path, items) VALUES (?1, ?2, ?3)
                     ON CONFLICT(project, path) DO UPDATE SET items = ?3",
                    params![project, path, items],
                )
            }
            .map(drop)
            .map_err(|e| sql_error(&e))
        })?;
        let sessions: Vec<Arc<Live>> = lock(&self.sessions)
            .values()
            .filter(|live| live.root == root)
            .cloned()
            .collect();
        let wanted = enabled(&list);
        for live in sessions {
            let Some(session) = live.session.get().cloned() else {
                continue;
            };
            let (wanted, file) = (wanted.clone(), PathBuf::from(path));
            let (windows, window) = (Arc::clone(&self.windows), live.window.clone());
            // The adapter may take its time; the page hears when it has answered.
            let sent = std::thread::Builder::new()
                .name("debug-breakpoints".into())
                .spawn(move || {
                    if let Err(error) = session.set_breakpoints(&file, wanted) {
                        tracing::warn!(%error, "breakpoints did not reach a debug session");
                    }
                    windows.notify(
                        &window,
                        BREAKPOINTS,
                        json!({ "path": file.display().to_string() }),
                    );
                });
            if let Err(error) = sent {
                tracing::warn!(%error, "breakpoints did not reach a debug session");
            }
        }
        Ok(())
    }

    /// The breakpoints of `window`'s project as the page shows them: each with what the
    /// window's sessions made of it.
    fn listing(&self, window: &str) -> Result<Value> {
        let root = self.project(window)?;
        let files = self.breakpoints(&root)?;
        let states: Vec<BTreeMap<PathBuf, Vec<BreakpointState>>> = lock(&self.sessions)
            .values()
            .filter(|live| live.window == window)
            .filter_map(|live| live.session.get().map(|s| s.breakpoints()))
            .collect();
        let listed: Vec<Value> = files
            .into_iter()
            .map(|(path, list)| {
                let known = states
                    .iter()
                    .find_map(|by_file| by_file.get(Path::new(&path)));
                let mut seen = known.map(|states| states.iter());
                let breakpoints: Vec<Value> = list
                    .iter()
                    .map(|b| {
                        let mut item = json!(b);
                        if b.enabled
                            && let Some(state) = seen.as_mut().and_then(Iterator::next)
                        {
                            item["verified"] = json!(state.verified);
                            item["actualLine"] = json!(state.actual_line);
                            item["message"] = json!(state.message);
                        }
                        item
                    })
                    .collect();
                json!({ "path": path, "breakpoints": breakpoints })
            })
            .collect();
        Ok(json!({ "files": listed }))
    }

    // Sessions.

    fn connection(&self, def: &AdapterDef, root: &Path, kind: &str) -> Result<Connection> {
        match &def.launch {
            AdapterLaunch::Program { program, args } => Ok(Connection::Spawn(AdapterCommand {
                program: program.clone(),
                args: args.clone(),
                env: Vec::new(),
                cwd: root.to_path_buf(),
            })),
            AdapterLaunch::Code { implementation } => {
                let caller = self
                    .caller
                    .get()
                    .ok_or_else(|| Error::new("debug.unavailable"))?;
                let answer = caller(
                    &def.plugin,
                    implementation,
                    ADAPTER,
                    &json!({ "project": root, "type": kind }),
                )?;
                let bad = |reason: &str| {
                    Error::new("debug.adapter.invalid")
                        .with("plugin", def.plugin.as_str())
                        .with("reason", reason)
                };
                let answer: AdapterAnswer =
                    serde_json::from_value(answer).map_err(|e| bad(&e.to_string()))?;
                match (answer.command, answer.port) {
                    (Some(program), None) => Ok(Connection::Spawn(AdapterCommand {
                        program,
                        args: answer.args,
                        env: answer.env.into_iter().collect(),
                        cwd: answer
                            .cwd
                            .map_or_else(|| root.to_path_buf(), |cwd| root.join(cwd)),
                    })),
                    (None, Some(port)) => Ok(Connection::Connect {
                        host: answer.host.unwrap_or_else(|| "127.0.0.1".into()),
                        port,
                    }),
                    _ => Err(bad("exactly one of command and port")),
                }
            }
        }
    }

    /// Debugs, as execution `id` of `window`, what `start` says; returns once the program is
    /// being debugged. The session's output and end go to `sink`.
    pub fn start(
        &self,
        window: &str,
        id: u64,
        name: &str,
        root: &Path,
        start: DebugStart,
        sink: Arc<dyn DebugSink>,
    ) -> Result<()> {
        let def = self
            .adapters
            .for_kind(&start.kind)
            .ok_or_else(|| Error::new("debug.adapter.none").with("type", start.kind.clone()))?;
        let connection = self.connection(&def, root, &start.kind)?;
        let live = Arc::new(Live {
            id,
            window: window.to_string(),
            root: root.to_path_buf(),
            name: name.to_string(),
            session: OnceLock::new(),
            announcing: Mutex::default(),
        });
        lock(&self.sessions).insert(id, Arc::clone(&live));
        self.announce(&live);
        let breakpoints = self
            .breakpoints(root)?
            .into_iter()
            .map(|(path, list)| (PathBuf::from(path), enabled(&list)))
            .filter(|(_, list)| !list.is_empty())
            .collect();
        let options = SessionOptions {
            adapter: AdapterOptions {
                name: format!("{}/{}", def.plugin, def.id),
                connection,
                adapter_id: start.kind.clone(),
                start_timeout: START_TIMEOUT,
            },
            request: start.request,
            arguments: start.arguments,
            start_timeout: START_TIMEOUT,
        };
        let relay = Arc::new(Relay {
            debugger: self.this.clone(),
            live: Arc::clone(&live),
            sink,
        });
        match Session::start(&options, breakpoints, relay) {
            Ok(session) => {
                let session = Arc::new(session);
                let _ = live.session.set(Arc::clone(&session));
                // Stopped while being set up: let it go.
                if !lock(&self.sessions).contains_key(&id) && !session.ended() {
                    session.stop();
                }
                self.announce(&live);
                self.windows
                    .notify(window, BREAKPOINTS, json!({ "path": Value::Null }));
                Ok(())
            }
            Err(error) => {
                lock(&self.sessions).remove(&id);
                self.windows.notify(
                    window,
                    SESSION,
                    json!({ "id": id, "name": name, "state": State::Terminated }),
                );
                Err(error)
            }
        }
    }

    fn session(&self, id: u64) -> Result<Arc<Session>> {
        lock(&self.sessions)
            .get(&id)
            .and_then(|live| live.session.get().cloned())
            .ok_or_else(|| Error::new("debug.session.unknown").with("session", id))
    }

    /// Ends session `id`, if there is one; waits for the adapter.
    pub fn stop(&self, id: u64) {
        let live = lock(&self.sessions).remove(&id);
        if let Some(session) = live.and_then(|live| live.session.get().cloned()) {
            session.stop();
        }
    }

    /// Ends session `id` on a thread of its own.
    pub fn stop_later(&self, id: u64) {
        let Some(this) = self.this.upgrade() else {
            return;
        };
        if !lock(&self.sessions).contains_key(&id) {
            return;
        }
        let started = std::thread::Builder::new()
            .name("debug-stop".into())
            .spawn(move || this.stop(id));
        if let Err(error) = started {
            tracing::warn!(%error, "a debug session was not stopped");
        }
    }

    /// Ends the sessions of `window`.
    pub fn window_closed(&self, window: &str) {
        let ids: Vec<u64> = lock(&self.sessions)
            .values()
            .filter(|live| live.window == window)
            .map(|live| live.id)
            .collect();
        for id in ids {
            self.stop_later(id);
        }
    }

    /// Ends every session, as the IDE quits.
    pub fn stop_all(&self) {
        let ids: Vec<u64> = lock(&self.sessions).keys().copied().collect();
        for id in ids {
            self.stop(id);
        }
    }

    /// Adds the `debug/*` methods for `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("debug/breakpoints", move |_params, _context| {
            this.listing(&label)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("debug/setBreakpoints", move |params, _context| {
            let params: SetParams = from_value(params)?;
            let root = this.project(&label)?;
            this.set_breakpoints(&root, &params.path, &params.breakpoints)?;
            this.listing(&label)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("debug/sessions", move |_params, _context| {
            let summaries: Vec<Value> = lock(&this.sessions)
                .values()
                .filter(|live| live.window == label)
                .map(|live| live.summary())
                .collect();
            Ok(Value::Array(summaries))
        })?;
        let this = Arc::clone(self);
        router.request("debug/threads", move |params, _context| {
            let params: SessionParams = from_value(params)?;
            to_value(&this.session(params.session)?.threads()?)
        })?;
        let this = Arc::clone(self);
        router.request("debug/stack", move |params, _context| {
            let params: StackParams = from_value(params)?;
            to_value(
                &this
                    .session(params.session)?
                    .stack(params.thread, params.levels)?,
            )
        })?;
        let this = Arc::clone(self);
        router.request("debug/scopes", move |params, _context| {
            let params: FrameParams = from_value(params)?;
            to_value(&this.session(params.session)?.scopes(params.frame)?)
        })?;
        let this = Arc::clone(self);
        router.request("debug/variables", move |params, _context| {
            let params: ReferenceParams = from_value(params)?;
            to_value(&this.session(params.session)?.variables(params.reference)?)
        })?;
        let this = Arc::clone(self);
        router.request("debug/evaluate", move |params, _context| {
            let params: EvaluateParams = from_value(params)?;
            let context = params.context.as_deref().unwrap_or("watch");
            to_value(&this.session(params.session)?.evaluate(
                &params.expression,
                params.frame,
                context,
            )?)
        })?;
        let this = Arc::clone(self);
        router.request("debug/resume", move |params, _context| {
            let params: ThreadParams = from_value(params)?;
            this.session(params.session)?.resume(params.thread)?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("debug/pause", move |params, _context| {
            let params: ThreadParams = from_value(params)?;
            this.session(params.session)?.pause(params.thread)?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("debug/step", move |params, _context| {
            let params: StepParams = from_value(params)?;
            this.session(params.session)?
                .step(params.thread, params.step)?;
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "debugger_test.rs"]
mod tests;
