//! One debug session: the program the adapter launches or attaches to, as the IDE sees it.
//!
//! [`Session::start`] goes through the protocol's start: `initialize`, then `launch` or
//! `attach`; once the adapter says `initialized`, the breakpoints of every file, the exception
//! filters the adapter turns on by default and `configurationDone`; then the answer to
//! `launch` / `attach`. From then on the adapter's events keep the session's [`State`], threads
//! and breakpoints current and are passed on to a [`SessionListener`] as [`SessionEvent`]s.
//!
//! Breakpoints may be set before the session starts and any time after: those of a file are
//! always sent whole, as the protocol wants.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::client::{AdapterEvents, AdapterOptions, DebugAdapter, lock};

/// How long the adapter may take to answer a request about the program.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// How long stopping may take before the adapter is let go.
pub const STOP_TIMEOUT: Duration = Duration::from_secs(3);

/// Whether the adapter starts the program or reaches one that runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Request {
    Launch,
    Attach,
}

impl Request {
    fn command(self) -> &'static str {
        match self {
            Self::Launch => "launch",
            Self::Attach => "attach",
        }
    }
}

/// What to debug and through which adapter.
#[derive(Debug, Clone)]
pub struct SessionOptions {
    pub adapter: AdapterOptions,
    pub request: Request,
    /// The adapter's own `launch` / `attach` arguments.
    pub arguments: Value,
    /// The exception filters to stop at; without, those the adapter turns on by itself.
    pub exceptions: Option<Vec<String>>,
    /// How long `launch` / `attach` and the handshake may take.
    pub start_timeout: Duration,
}

/// The exception a thread stopped at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExceptionInfo {
    /// What it is, such as the name of its class.
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Where it was thrown, as the program would write it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stack: Option<String>,
}

/// What `description` says beyond the exception's `id`: some adapters quote it and put the id
/// in front.
pub(crate) fn message(id: &str, description: &str) -> Option<String> {
    let mut said = description.trim();
    if let Some(inner) = said.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        said = inner.trim();
    }
    if let Some(rest) = said.strip_prefix(id)
        && (rest.is_empty() || rest.starts_with(':'))
    {
        said = rest.trim_start_matches(':').trim();
    }
    (!said.is_empty()).then(|| said.to_string())
}

/// A line breakpoint as the user set it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Breakpoint {
    /// 1-based.
    pub line: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    /// A log point's message: logged instead of stopping.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hit_condition: Option<String>,
}

/// What the adapter made of a breakpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakpointState {
    /// The line the user set it on.
    pub line: u32,
    /// Whether the adapter could set it.
    pub verified: bool,
    /// The line the adapter moved it to, when another.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual_line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip)]
    id: Option<i64>,
}

/// Where the program is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Starting,
    Running,
    Stopped,
    Terminated,
}

/// Why and where the program stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stopped {
    /// Such as `breakpoint`, `step`, `exception`, `pause` or `entry`.
    pub reason: String,
    pub thread: Option<i64>,
    pub all_threads: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: i64,
    pub name: String,
}

/// A stack frame; `path` is its source file when it has one on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub id: i64,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// The source's name, for frames without a file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub line: u32,
    pub column: u32,
    /// `subtle` for frames of no interest, such as library code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub name: String,
    /// Asked for with [`Session::variables`].
    pub reference: i64,
    pub expensive: bool,
}

/// A variable, or a value an expression evaluated to; `reference` is non-zero when it has
/// children.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Variable {
    pub name: String,
    pub value: String,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub reference: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evaluate_name: Option<String>,
}

/// A step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Step {
    Over,
    Into,
    Out,
}

/// What of a watched field stops the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WatchAccess {
    Read,
    Write,
    ReadWrite,
}

/// A field the program stops at when it is used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Watch {
    /// The adapter's name for it.
    pub id: String,
    /// What it is, for the user.
    pub description: String,
    pub access: WatchAccess,
    /// Whether the adapter could watch it.
    pub verified: bool,
}

/// What happened in the session.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    /// The [`State`] or why it stopped changed.
    State,
    /// The program or the adapter wrote something: `category` is `stdout`, `stderr`,
    /// `console` or another the adapter uses.
    Output { category: String, text: String },
    /// What the adapter made of the breakpoints of `path` changed.
    Breakpoints { path: PathBuf },
    /// Threads started or ended.
    Threads,
    /// The session is over.
    Ended { exit_code: Option<i64> },
}

/// Hears what happens. Calls come on the thread that reads the adapter's output, or the one
/// that asked: they must return quickly and must not call back into the session.
pub trait SessionListener: Send + Sync {
    fn on(&self, event: SessionEvent);
}

#[derive(Debug)]
struct Status {
    state: State,
    stopped: Option<Stopped>,
    threads: BTreeMap<i64, Thread>,
    /// By file: what the user set and what the adapter made of it, in the same order.
    breakpoints: BTreeMap<PathBuf, (Vec<Breakpoint>, Vec<BreakpointState>)>,
    /// The exception filters the user chose, when they did.
    exceptions: Option<Vec<String>>,
    watches: Vec<Watch>,
    exit_code: Option<i64>,
    /// How many times the program stopped, so an answer that comes after a newer stop does
    /// not undo it.
    stops: u64,
    initialized: bool,
    /// Whether breakpoints go to the adapter as they change.
    configured: bool,
    ended: bool,
}

struct Shared {
    status: Mutex<Status>,
    changed: Condvar,
    listener: Arc<dyn SessionListener>,
}

impl Shared {
    fn update<T>(&self, change: impl FnOnce(&mut Status) -> T) -> T {
        let value = change(&mut lock(&self.status));
        self.changed.notify_all();
        value
    }

    fn end(&self) {
        let exit_code = self.update(|status| {
            if status.ended {
                return None;
            }
            status.ended = true;
            status.state = State::Terminated;
            status.stopped = None;
            Some(status.exit_code)
        });
        if let Some(exit_code) = exit_code {
            self.listener.on(SessionEvent::State);
            self.listener.on(SessionEvent::Ended { exit_code });
        }
    }
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn line(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|n| u32::try_from(n).ok())
}

impl AdapterEvents for Shared {
    fn event(&self, event: &str, body: Value) {
        match event {
            "initialized" => self.update(|status| status.initialized = true),
            "stopped" => {
                let stopped = Stopped {
                    reason: text(&body["reason"]).unwrap_or_else(|| "unknown".into()),
                    thread: body["threadId"].as_i64(),
                    all_threads: body["allThreadsStopped"].as_bool().unwrap_or(false),
                    description: text(&body["description"]),
                    text: text(&body["text"]),
                };
                self.update(|status| {
                    status.state = State::Stopped;
                    status.stopped = Some(stopped);
                    status.stops += 1;
                });
                self.listener.on(SessionEvent::State);
            }
            "continued" => {
                self.update(|status| {
                    if status.state != State::Terminated {
                        status.state = State::Running;
                        status.stopped = None;
                    }
                });
                self.listener.on(SessionEvent::State);
            }
            "thread" => {
                let Some(id) = body["threadId"].as_i64() else {
                    return;
                };
                let started = body["reason"] == "started";
                self.update(|status| {
                    if started {
                        status.threads.entry(id).or_insert_with(|| Thread {
                            id,
                            name: format!("Thread {id}"),
                        });
                    } else {
                        status.threads.remove(&id);
                    }
                });
                self.listener.on(SessionEvent::Threads);
            }
            "output" => {
                let category = text(&body["category"]).unwrap_or_else(|| "console".into());
                if category == "telemetry" {
                    return;
                }
                if let Some(text) = text(&body["output"]) {
                    self.listener.on(SessionEvent::Output { category, text });
                }
            }
            "breakpoint" => {
                let breakpoint = &body["breakpoint"];
                let Some(id) = breakpoint["id"].as_i64() else {
                    return;
                };
                let path = self.update(|status| {
                    for (path, (_, states)) in &mut status.breakpoints {
                        if let Some(state) = states.iter_mut().find(|s| s.id == Some(id)) {
                            apply(state, breakpoint);
                            return Some(path.clone());
                        }
                    }
                    None
                });
                if let Some(path) = path {
                    self.listener.on(SessionEvent::Breakpoints { path });
                }
            }
            "exited" => self.update(|status| status.exit_code = body["exitCode"].as_i64()),
            "terminated" => self.end(),
            _ => {}
        }
    }

    fn exited(&self) {
        self.end();
    }
}

/// Takes what the adapter says of a breakpoint into `state`.
fn apply(state: &mut BreakpointState, answer: &Value) {
    if let Some(verified) = answer["verified"].as_bool() {
        state.verified = verified;
    }
    if let Some(id) = answer["id"].as_i64() {
        state.id = Some(id);
    }
    state.actual_line = line(&answer["line"]).filter(|&l| l != state.line);
    state.message = text(&answer["message"]);
}

fn unverified(breakpoints: &[Breakpoint]) -> Vec<BreakpointState> {
    breakpoints
        .iter()
        .map(|b| BreakpointState {
            line: b.line,
            verified: false,
            actual_line: None,
            message: None,
            id: None,
        })
        .collect()
}

/// A debug session that runs.
pub struct Session {
    adapter: DebugAdapter,
    shared: Arc<Shared>,
    request: Request,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("adapter", &self.adapter.name())
            .finish_non_exhaustive()
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

impl Session {
    /// Starts debugging with `breakpoints` set, by file; fails when the adapter cannot be
    /// reached or will not debug the program.
    pub fn start(
        options: &SessionOptions,
        breakpoints: BTreeMap<PathBuf, Vec<Breakpoint>>,
        listener: Arc<dyn SessionListener>,
    ) -> Result<Self> {
        let shared = Arc::new(Shared {
            status: Mutex::new(Status {
                state: State::Starting,
                stopped: None,
                threads: BTreeMap::new(),
                breakpoints: breakpoints
                    .into_iter()
                    .map(|(path, list)| {
                        let states = unverified(&list);
                        (path, (list, states))
                    })
                    .collect(),
                exceptions: options.exceptions.clone(),
                watches: Vec::new(),
                exit_code: None,
                stops: 0,
                initialized: false,
                configured: false,
                ended: false,
            }),
            changed: Condvar::new(),
            listener,
        });
        let events: Arc<dyn AdapterEvents> = Arc::clone(&shared) as Arc<dyn AdapterEvents>;
        let adapter = DebugAdapter::start(&options.adapter, events)?;
        let session = Self {
            adapter,
            shared,
            request: options.request,
        };
        let deadline = Instant::now() + options.start_timeout;
        match session.handshake(options, deadline) {
            Ok(()) => Ok(session),
            Err(error) => {
                session.adapter.close();
                // What the adapter said tells more than that it did not start.
                let reason = (error.code() == "dap.request-failed")
                    .then(|| error.param("message").cloned())
                    .flatten()
                    .filter(|reason| *reason != "".into());
                let failed = match reason {
                    Some(reason) => Error::new("dap.start-refused").with("reason", reason),
                    None => Error::new("dap.start-failed"),
                };
                Err(failed
                    .with("adapter", options.adapter.name.as_str())
                    .caused_by(error))
            }
        }
    }

    fn handshake(&self, options: &SessionOptions, deadline: Instant) -> Result<()> {
        let answer = self
            .adapter
            .send(options.request.command(), options.arguments.clone())?;
        // `initialized` may come before or after the answer; a failed answer ends the wait.
        let mut answered = None;
        loop {
            if answered.is_none()
                && let Some(outcome) = answer.ready()
            {
                answered = Some(outcome?);
            }
            let status = lock(&self.shared.status);
            if status.initialized {
                break;
            }
            if status.ended {
                return Err(Error::new("dap.exited").with("adapter", self.adapter.name()));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::new("dap.timeout")
                    .with("adapter", self.adapter.name())
                    .with("command", "initialized"));
            }
            let _ = self
                .shared
                .changed
                .wait_timeout(status, left.min(Duration::from_millis(50)));
        }
        let (files, exceptions) = self.shared.update(|status| {
            status.configured = true;
            let files: Vec<(PathBuf, Vec<Breakpoint>)> = status
                .breakpoints
                .iter()
                .map(|(path, (list, _))| (path.clone(), list.clone()))
                .collect();
            (files, status.exceptions.clone())
        });
        for (path, list) in files {
            if let Err(error) = self.send_breakpoints(&path, &list) {
                tracing::warn!(%error, path = %path.display(), "breakpoints were not set");
            }
        }
        let filters = self.adapter.capabilities()["exceptionBreakpointFilters"].as_array();
        if let Some(filters) = filters {
            let on = exceptions.unwrap_or_else(|| {
                filters
                    .iter()
                    .filter(|f| f["default"].as_bool().unwrap_or(false))
                    .filter_map(|f| text(&f["filter"]))
                    .collect()
            });
            self.send_exceptions(&on)?;
        }
        if self.adapter.supports("supportsConfigurationDoneRequest") {
            self.adapter
                .request("configurationDone", Value::Null, REQUEST_TIMEOUT)?;
        }
        if answered.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            answer.wait(left.max(Duration::from_millis(10)))?;
        }
        let changed = self.shared.update(|status| {
            let starting = status.state == State::Starting;
            if starting {
                status.state = State::Running;
            }
            starting
        });
        if changed {
            self.shared.listener.on(SessionEvent::State);
        }
        Ok(())
    }

    /// The adapter's capabilities.
    pub fn capabilities(&self) -> &Value {
        self.adapter.capabilities()
    }

    pub fn state(&self) -> State {
        lock(&self.shared.status).state
    }

    /// Why the program stopped, while it is stopped.
    pub fn stopped(&self) -> Option<Stopped> {
        lock(&self.shared.status).stopped.clone()
    }

    pub fn exit_code(&self) -> Option<i64> {
        lock(&self.shared.status).exit_code
    }

    /// What the adapter made of the breakpoints of every file.
    pub fn breakpoints(&self) -> BTreeMap<PathBuf, Vec<BreakpointState>> {
        lock(&self.shared.status)
            .breakpoints
            .iter()
            .map(|(path, (_, states))| (path.clone(), states.clone()))
            .collect()
    }

    fn send_breakpoints(&self, path: &Path, list: &[Breakpoint]) -> Result<Vec<BreakpointState>> {
        let answer = self.adapter.request(
            "setBreakpoints",
            json!({
                "source": { "path": path, "name": file_name(path) },
                "breakpoints": list,
                "lines": list.iter().map(|b| b.line).collect::<Vec<_>>(),
                "sourceModified": false,
            }),
            REQUEST_TIMEOUT,
        )?;
        let mut states = unverified(list);
        if let Some(answers) = answer["breakpoints"].as_array() {
            for (state, answer) in states.iter_mut().zip(answers) {
                apply(state, answer);
            }
        }
        let kept = states.clone();
        self.shared.update(|status| {
            status
                .breakpoints
                .insert(path.to_path_buf(), (list.to_vec(), states));
        });
        Ok(kept)
    }

    /// Sets the breakpoints of `path`, replacing those it had; before the adapter is ready
    /// for them they are kept and sent once it is.
    pub fn set_breakpoints(
        &self,
        path: &Path,
        list: Vec<Breakpoint>,
    ) -> Result<Vec<BreakpointState>> {
        let send = self.shared.update(|status| {
            let send = status.configured && !status.ended;
            if !send {
                let states = unverified(&list);
                status
                    .breakpoints
                    .insert(path.to_path_buf(), (list.clone(), states));
            }
            send
        });
        if send {
            self.send_breakpoints(path, &list)
        } else {
            Ok(unverified(&list))
        }
    }

    fn send_exceptions(&self, filters: &[String]) -> Result<()> {
        self.adapter
            .request(
                "setExceptionBreakpoints",
                json!({ "filters": filters }),
                REQUEST_TIMEOUT,
            )
            .map(drop)
    }

    /// Stops at the exceptions `filters` name from now on; before the adapter is ready they
    /// are kept and sent once it is.
    pub fn set_exceptions(&self, filters: Vec<String>) -> Result<()> {
        let send = self.shared.update(|status| {
            status.exceptions = Some(filters.clone());
            status.configured && !status.ended
        });
        if send {
            self.send_exceptions(&filters)
        } else {
            Ok(())
        }
    }

    /// Whether the program can stop when a field is used.
    pub fn can_watch(&self) -> bool {
        self.adapter.supports("supportsDataBreakpoints")
    }

    /// The fields watched.
    pub fn watches(&self) -> Vec<Watch> {
        lock(&self.shared.status).watches.clone()
    }

    /// Stops when `name`, a child of the variable `reference`, is used as `access` says;
    /// `dap.not-watchable` for what the adapter cannot watch, such as a local variable.
    pub fn watch(&self, reference: i64, name: &str, access: WatchAccess) -> Result<Vec<Watch>> {
        let answer = self.adapter.request(
            "dataBreakpointInfo",
            json!({ "variablesReference": reference, "name": name }),
            REQUEST_TIMEOUT,
        )?;
        let Some(id) = text(&answer["dataId"]) else {
            return Err(Error::new("dap.not-watchable").with("name", name));
        };
        let description = text(&answer["description"]).unwrap_or_else(|| name.to_string());
        let mut watches = self.watches();
        watches.retain(|w| w.id != id);
        watches.push(Watch {
            id,
            description,
            access,
            verified: false,
        });
        self.send_watches(watches)
    }

    /// Watches the field `id` no more.
    pub fn unwatch(&self, id: &str) -> Result<Vec<Watch>> {
        let mut watches = self.watches();
        watches.retain(|w| w.id != id);
        self.send_watches(watches)
    }

    fn send_watches(&self, mut watches: Vec<Watch>) -> Result<Vec<Watch>> {
        let wanted: Vec<Value> = watches
            .iter()
            .map(|w| json!({ "dataId": w.id, "accessType": w.access }))
            .collect();
        let answer = self.adapter.request(
            "setDataBreakpoints",
            json!({ "breakpoints": wanted }),
            REQUEST_TIMEOUT,
        )?;
        for (index, watch) in watches.iter_mut().enumerate() {
            watch.verified = answer["breakpoints"][index]["verified"]
                .as_bool()
                .unwrap_or(false);
        }
        self.shared
            .update(|status| status.watches.clone_from(&watches));
        Ok(watches)
    }

    /// The exception `thread` stopped at; none when the adapter cannot say.
    pub fn exception(&self, thread: i64) -> Result<Option<ExceptionInfo>> {
        if !self.adapter.supports("supportsExceptionInfoRequest") {
            return Ok(None);
        }
        let answer = self.adapter.request(
            "exceptionInfo",
            json!({ "threadId": thread }),
            REQUEST_TIMEOUT,
        )?;
        Ok(text(&answer["exceptionId"]).map(|id| ExceptionInfo {
            description: text(&answer["description"]).and_then(|d| message(&id, &d)),
            id,
            stack: text(&answer["details"]["stackTrace"]).filter(|s| !s.trim().is_empty()),
        }))
    }

    /// Asks the adapter `command`, one of its own that the protocol does not know.
    pub fn custom(&self, command: &str, arguments: Value, timeout: Duration) -> Result<Value> {
        self.adapter.request(command, arguments, timeout)
    }

    /// The program's threads, asked of the adapter.
    pub fn threads(&self) -> Result<Vec<Thread>> {
        let answer = self
            .adapter
            .request("threads", Value::Null, REQUEST_TIMEOUT)?;
        let threads: Vec<Thread> = answer["threads"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| {
                Some(Thread {
                    id: t["id"].as_i64()?,
                    name: text(&t["name"]).unwrap_or_default(),
                })
            })
            .collect();
        self.shared.update(|status| {
            status.threads = threads.iter().map(|t| (t.id, t.clone())).collect();
        });
        Ok(threads)
    }

    /// The stack of a stopped `thread`, innermost first, at most `levels` frames (0 for all).
    pub fn stack(&self, thread: i64, levels: u32) -> Result<Vec<Frame>> {
        let answer = self.adapter.request(
            "stackTrace",
            json!({ "threadId": thread, "startFrame": 0, "levels": levels }),
            REQUEST_TIMEOUT,
        )?;
        Ok(answer["stackFrames"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| {
                let source = &f["source"];
                Some(Frame {
                    id: f["id"].as_i64()?,
                    name: text(&f["name"]).unwrap_or_default(),
                    path: text(&source["path"]).map(PathBuf::from),
                    source: text(&source["name"]),
                    line: line(&f["line"]).unwrap_or(0),
                    column: line(&f["column"]).unwrap_or(0),
                    hint: text(&f["presentationHint"])
                        .or_else(|| text(&source["presentationHint"]))
                        .filter(|h| h != "normal"),
                })
            })
            .collect())
    }

    pub fn scopes(&self, frame: i64) -> Result<Vec<Scope>> {
        let answer =
            self.adapter
                .request("scopes", json!({ "frameId": frame }), REQUEST_TIMEOUT)?;
        Ok(answer["scopes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| Scope {
                name: text(&s["name"]).unwrap_or_default(),
                reference: s["variablesReference"].as_i64().unwrap_or(0),
                expensive: s["expensive"].as_bool().unwrap_or(false),
            })
            .collect())
    }

    /// The children of a scope or variable.
    pub fn variables(&self, reference: i64) -> Result<Vec<Variable>> {
        let answer = self.adapter.request(
            "variables",
            json!({ "variablesReference": reference }),
            REQUEST_TIMEOUT,
        )?;
        Ok(answer["variables"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| Variable {
                name: text(&v["name"]).unwrap_or_default(),
                value: text(&v["value"]).unwrap_or_default(),
                kind: text(&v["type"]).filter(|t| !t.is_empty()),
                reference: v["variablesReference"].as_i64().unwrap_or(0),
                evaluate_name: text(&v["evaluateName"]),
            })
            .collect())
    }

    /// Evaluates `expression` in `frame` (or globally); `context` is `watch`, `repl` or
    /// `hover`.
    pub fn evaluate(
        &self,
        expression: &str,
        frame: Option<i64>,
        context: &str,
    ) -> Result<Variable> {
        let mut arguments = json!({ "expression": expression, "context": context });
        if let Some(frame) = frame {
            arguments["frameId"] = json!(frame);
        }
        let answer = self
            .adapter
            .request("evaluate", arguments, REQUEST_TIMEOUT)?;
        Ok(Variable {
            name: expression.to_string(),
            value: text(&answer["result"]).unwrap_or_default(),
            kind: text(&answer["type"]).filter(|t| !t.is_empty()),
            reference: answer["variablesReference"].as_i64().unwrap_or(0),
            evaluate_name: Some(expression.to_string()),
        })
    }

    fn stops(&self) -> u64 {
        lock(&self.shared.status).stops
    }

    /// The program runs on once the adapter agrees, unless it stopped again meanwhile.
    fn running(&self, stops: u64) {
        let changed = self.shared.update(|status| {
            let stopped = status.state == State::Stopped && status.stops == stops;
            if stopped {
                status.state = State::Running;
                status.stopped = None;
            }
            stopped
        });
        if changed {
            self.shared.listener.on(SessionEvent::State);
        }
    }

    /// Lets `thread` (and, as most adapters do, the others) run on.
    pub fn resume(&self, thread: i64) -> Result<()> {
        let stops = self.stops();
        self.adapter
            .request("continue", json!({ "threadId": thread }), REQUEST_TIMEOUT)?;
        self.running(stops);
        Ok(())
    }

    pub fn step(&self, thread: i64, step: Step) -> Result<()> {
        let command = match step {
            Step::Over => "next",
            Step::Into => "stepIn",
            Step::Out => "stepOut",
        };
        let stops = self.stops();
        self.adapter
            .request(command, json!({ "threadId": thread }), REQUEST_TIMEOUT)?;
        self.running(stops);
        Ok(())
    }

    pub fn pause(&self, thread: i64) -> Result<()> {
        self.adapter
            .request("pause", json!({ "threadId": thread }), REQUEST_TIMEOUT)
            .map(drop)
    }

    /// Ends the session: a launched program is ended, one attached to is let go on.
    pub fn stop(&self) {
        if self.state() == State::Terminated && !self.adapter.is_connected() {
            return;
        }
        let launched = self.request == Request::Launch;
        if launched && self.adapter.supports("supportsTerminateRequest") {
            let _ = self.adapter.request("terminate", Value::Null, STOP_TIMEOUT);
        }
        let _ = self.adapter.request(
            "disconnect",
            json!({ "restart": false, "terminateDebuggee": launched }),
            STOP_TIMEOUT,
        );
        self.adapter.close_within(STOP_TIMEOUT);
        self.shared.end();
    }

    /// Whether the session is over.
    pub fn ended(&self) -> bool {
        lock(&self.shared.status).ended
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.adapter.close();
    }
}

#[cfg(test)]
#[path = "session_test.rs"]
mod tests;
