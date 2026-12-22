//! The JVM sidecar: a Java process (`lib/sidecar.jar`, source in the plugin's `jvm/sidecar/`)
//! that runs work only a JVM can do, for other plugins, as services it loads from the jars on its
//! class path.
//!
//! The plugin talks to it over its standard streams with `Content-Length` frames and JSON-RPC
//! 2.0, as the IDE talks to plugin processes: `<service>/<method>` requests; `$/cancel {id}` to
//! give up on one; notifications from the sidecar (`$/log {level, text}` for the IDE's log, and
//! a service's own about a call, `{id, data}`, which go to that call's listener, see
//! [`Sidecar::call_with`]); `bridge/shutdown` and `exit` to stop it. Its
//! errors carry the IDE's `{code, params}`. Right after starting, `bridge/info` checks that the
//! sidecar speaks [`PROTOCOL`].
//!
//! [`Pool`] keeps one sidecar per purpose and Java runtime, and stops those left idle.
//!
//! Errors: `bridge.sidecar-start` (`reason`), `bridge.sidecar-exited` (`output`), `bridge.
//! sidecar-timeout` (`method`), `bridge.protocol` (`expected`, `found`), and those the services
//! answer.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use devforge_process_sdk::{RpcId, RpcMessage, read_frame, write_frame};
use serde_json::{Value, json};

/// The protocol version this plugin speaks.
pub const PROTOCOL: i64 = 1;
/// The class the sidecar starts with.
pub const MAIN: &str = "org.devlive.devforge.bridge.Main";
/// How long starting may take, `bridge/info` included.
pub const START_TIMEOUT: Duration = Duration::from_secs(30);
/// Lines of the sidecar's error output kept to explain an exit.
const KEPT_LINES: usize = 20;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// How to start a sidecar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// The `java` to run it with.
    pub java: PathBuf,
    /// `sidecar.jar` first, then the jars of the services it should load.
    pub classpath: Vec<PathBuf>,
    /// Options for the JVM (`-Xmx1g`…), before the class path.
    pub jvm_args: Vec<String>,
}

impl Launch {
    /// The options every sidecar gets, then [`Self::jvm_args`].
    pub fn command(&self) -> Command {
        let separator = if cfg!(windows) { ";" } else { ":" };
        let classpath: Vec<String> = self
            .classpath
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        let mut command = Command::new(&self.java);
        command
            .args([
                "-Xss4m",
                "-XX:+UseSerialGC",
                "-XX:MaxRAMPercentage=25",
                "-Djava.awt.headless=true",
                "-Dfile.encoding=UTF-8",
                "-Dstdout.encoding=UTF-8",
                "-Dstderr.encoding=UTF-8",
            ])
            .args(&self.jvm_args)
            .arg("-cp")
            .arg(classpath.join(separator))
            .arg(MAIN)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }
}

/// What the sidecar tells the plugin on its own: `(method, params)`.
pub type Notes = Arc<dyn Fn(&str, &Value) + Send + Sync>;

type Waiting = Option<HashMap<i64, Sender<Result<Value>>>>;

/// Who hears the notifications about a call, by the call's id.
type Listeners = Mutex<HashMap<i64, Notes>>;

/// What `bridge/info` answers.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub protocol: i64,
    pub java_version: String,
    #[serde(default)]
    pub java_vendor: String,
    pub pid: u32,
    pub services: Vec<String>,
}

/// A running sidecar.
pub struct Sidecar {
    child: Mutex<Child>,
    input: Mutex<ChildStdin>,
    waiting: Arc<Mutex<Waiting>>,
    listeners: Arc<Listeners>,
    next: AtomicI64,
    last_used: Mutex<Instant>,
    output: Arc<Mutex<VecDeque<String>>>,
    info: Option<Info>,
}

impl std::fmt::Debug for Sidecar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sidecar").field("info", &self.info).finish()
    }
}

impl Sidecar {
    /// Starts a sidecar and checks that it speaks [`PROTOCOL`].
    pub fn start(launch: &Launch, notes: Notes) -> Result<Self> {
        let mut child = launch.command().spawn().map_err(|e| {
            Error::new("bridge.sidecar-start")
                .with("reason", format!("{}: {e}", launch.java.display()))
        })?;
        let input = child.stdin.take().ok_or_else(|| start_error("no stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| start_error("no stdout"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| start_error("no stderr"))?;
        let waiting: Arc<Mutex<Waiting>> = Arc::new(Mutex::new(Some(HashMap::new())));
        let listeners: Arc<Listeners> = Arc::default();
        let output = Arc::new(Mutex::new(VecDeque::new()));
        {
            let output = Arc::clone(&output);
            spawn("jvm-bridge-stderr", move || {
                for line in BufReader::new(stderr)
                    .lines()
                    .map_while(std::io::Result::ok)
                {
                    eprintln!("jvm-bridge sidecar: {line}");
                    let mut kept = lock(&output);
                    if kept.len() == KEPT_LINES {
                        kept.pop_front();
                    }
                    kept.push_back(line);
                }
            })?;
        }
        {
            let waiting = Arc::clone(&waiting);
            let listeners = Arc::clone(&listeners);
            let output = Arc::clone(&output);
            spawn("jvm-bridge-reader", move || {
                read_messages(BufReader::new(stdout), &waiting, &listeners, &notes);
                // The sidecar is gone: whoever waits hears it.
                let left = lock(&waiting).take().unwrap_or_default();
                // Give the error output a moment to arrive for the explanation.
                std::thread::sleep(Duration::from_millis(100));
                let text: Vec<String> = lock(&output).iter().cloned().collect();
                for (_, sender) in left {
                    let _ = sender.send(Err(exited(&text)));
                }
            })?;
        }
        let mut sidecar = Self {
            child: Mutex::new(child),
            input: Mutex::new(input),
            waiting,
            listeners,
            next: AtomicI64::new(0),
            last_used: Mutex::new(Instant::now()),
            output,
            info: None,
        };
        let answer = sidecar.request("bridge/info", json!({}), START_TIMEOUT)?;
        let info: Info = serde_json::from_value(answer.clone()).map_err(|_| {
            Error::new("bridge.protocol")
                .with("expected", PROTOCOL)
                .with(
                    "found",
                    answer
                        .get("protocol")
                        .cloned()
                        .unwrap_or(Value::Null)
                        .to_string(),
                )
        })?;
        if info.protocol != PROTOCOL {
            return Err(Error::new("bridge.protocol")
                .with("expected", PROTOCOL)
                .with("found", info.protocol));
        }
        sidecar.info = Some(info);
        Ok(sidecar)
    }

    /// What it said about itself when it started.
    pub fn info(&self) -> Option<&Info> {
        self.info.as_ref()
    }

    /// Calls `method`, waiting at most `timeout`.
    pub fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        self.call(method, params, timeout, &|| false)
    }

    /// Calls `method`, waiting at most `timeout`; when `cancelled` says so, asks the sidecar to
    /// stop and answers `task.cancelled`.
    pub fn call(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Value> {
        self.call_with(method, params, timeout, cancelled, None)
    }

    /// [`Self::call`], handing what the service tells about the call (`$/log` lines among it)
    /// to `listener` as `(method, data)` while it runs.
    pub fn call_with(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        cancelled: &dyn Fn() -> bool,
        listener: Option<Notes>,
    ) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        let (sender, answer) = mpsc::channel();
        match lock(&self.waiting).as_mut() {
            Some(waiting) => {
                waiting.insert(id, sender);
            }
            None => return Err(exited(&self.output_lines())),
        }
        if let Some(listener) = listener {
            lock(&self.listeners).insert(id, listener);
        }
        self.touch();
        let sent = self.send(&RpcMessage::request(id, method, params));
        if let Err(error) = sent {
            self.forget(id);
            return Err(error);
        }
        let deadline = Instant::now() + timeout;
        let outcome = loop {
            let now = Instant::now();
            if now >= deadline {
                break Err(Error::new("bridge.sidecar-timeout").with("method", method));
            }
            let wait = (deadline - now).min(Duration::from_millis(100));
            match answer.recv_timeout(wait) {
                Ok(outcome) => break outcome,
                Err(RecvTimeoutError::Disconnected) => break Err(exited(&self.output_lines())),
                Err(RecvTimeoutError::Timeout) => {}
            }
            if cancelled() {
                let _ = self.send(&RpcMessage::notification("$/cancel", json!({ "id": id })));
                // The service may take a moment to notice; do not wait for it past that.
                let _ = answer.recv_timeout(Duration::from_secs(5));
                break Err(Error::cancelled());
            }
        };
        self.forget(id);
        self.touch();
        outcome
    }

    fn forget(&self, id: i64) {
        if let Some(waiting) = lock(&self.waiting).as_mut() {
            waiting.remove(&id);
        }
        lock(&self.listeners).remove(&id);
    }

    fn touch(&self) {
        *lock(&self.last_used) = Instant::now();
    }

    fn send(&self, message: &RpcMessage) -> Result<()> {
        let mut input = lock(&self.input);
        write_frame(&mut *input, &message.encode())
            .and_then(|()| {
                input
                    .flush()
                    .map_err(|e| Error::new("process.io").with("reason", e.to_string()))
            })
            .map_err(|_| exited(&self.output_lines()))
    }

    fn output_lines(&self) -> Vec<String> {
        lock(&self.output).iter().cloned().collect()
    }

    /// Whether the process still runs.
    pub fn alive(&self) -> bool {
        matches!(lock(&self.child).try_wait(), Ok(None))
    }

    /// Whether a call is waiting for its answer.
    pub fn busy(&self) -> bool {
        lock(&self.waiting).as_ref().is_some_and(|w| !w.is_empty())
    }

    /// How long since a call last started or ended.
    pub fn idle_for(&self) -> Duration {
        lock(&self.last_used).elapsed()
    }

    /// Asks it to stop, waiting at most `grace` before killing it.
    pub fn shutdown(&self, grace: Duration) {
        if self.alive() {
            let _ = self.request("bridge/shutdown", Value::Null, grace);
            let deadline = Instant::now() + grace;
            while self.alive() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let mut child = lock(&self.child);
        if matches!(child.try_wait(), Ok(None)) {
            let _ = child.kill();
        }
        let _ = child.wait();
    }
}

impl Drop for Sidecar {
    fn drop(&mut self) {
        let child = self.child.get_mut().unwrap_or_else(|p| p.into_inner());
        if matches!(child.try_wait(), Ok(None)) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn start_error(reason: &str) -> Error {
    Error::new("bridge.sidecar-start").with("reason", reason)
}

fn exited(output: &[String]) -> Error {
    Error::new("bridge.sidecar-exited").with("output", output.join("\n"))
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .map(drop)
        .map_err(|e| Error::new("process.spawn.failed").with("reason", e.to_string()))
}

/// Hands each answer to the call waiting for it, each notification about a call to its listener
/// and every other to `notes`, until the stream ends or breaks.
fn read_messages(
    mut reader: impl BufRead,
    waiting: &Mutex<Waiting>,
    listeners: &Listeners,
    notes: &Notes,
) {
    while let Ok(Some(frame)) = read_frame(&mut reader) {
        let Ok(message) = RpcMessage::decode(&frame) else {
            continue;
        };
        match message {
            RpcMessage::Response {
                id: Some(RpcId::Number(id)),
                outcome,
            } => {
                let sender = lock(waiting).as_mut().and_then(|w| w.remove(&id));
                if let Some(sender) = sender {
                    let _ =
                        sender.send(outcome.map_err(devforge_process_sdk::RpcError::into_error));
                }
            }
            RpcMessage::Notification { method, params } => {
                let about = params.get("id").and_then(Value::as_i64);
                // Its own statement: the guard must be gone before the listener runs.
                let listener = about.and_then(|id| lock(listeners).get(&id).cloned());
                if let Some(listener) = listener {
                    listener(&method, params.get("data").unwrap_or(&Value::Null));
                    continue;
                }
                if method == "$/log" && about.is_none() {
                    let level = params
                        .get("level")
                        .and_then(Value::as_str)
                        .unwrap_or("info");
                    let text = params
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    eprintln!("jvm-bridge sidecar [{level}]: {text}");
                }
                notes(&method, &params);
            }
            _ => {}
        }
    }
}

/// Which sidecar: what it is for and the Java it runs on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub purpose: String,
    pub java: PathBuf,
    /// The services' jars: other jars need another sidecar.
    pub classpath: Vec<PathBuf>,
    pub jvm_args: Vec<String>,
}

/// The running sidecars, one per [`Key`].
pub struct Pool {
    sidecars: Mutex<HashMap<Key, Arc<Sidecar>>>,
    /// How long a sidecar may sit unused before [`Pool::reap`] stops it.
    pub idle: Duration,
    notes: Notes,
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pool").field("idle", &self.idle).finish()
    }
}

impl Pool {
    pub fn new(idle: Duration, notes: Notes) -> Self {
        Self {
            sidecars: Mutex::new(HashMap::new()),
            idle,
            notes,
        }
    }

    /// The running sidecar for `key`, else one started as `launch` says.
    pub fn get(&self, key: &Key, launch: impl FnOnce() -> Result<Launch>) -> Result<Arc<Sidecar>> {
        let mut sidecars = lock(&self.sidecars);
        if let Some(sidecar) = sidecars.get(key)
            && sidecar.alive()
        {
            return Ok(Arc::clone(sidecar));
        }
        let sidecar = Arc::new(Sidecar::start(&launch()?, Arc::clone(&self.notes))?);
        sidecars.insert(key.clone(), Arc::clone(&sidecar));
        Ok(sidecar)
    }

    /// How many sidecars run.
    pub fn len(&self) -> usize {
        lock(&self.sidecars).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Stops the sidecars that ended or sat idle for [`Pool::idle`] with no call waiting;
    /// answers how many went.
    pub fn reap(&self) -> usize {
        let gone: Vec<Arc<Sidecar>> = {
            let mut sidecars = lock(&self.sidecars);
            let keys: Vec<Key> = sidecars
                .iter()
                .filter(|(_, s)| !s.alive() || (!s.busy() && s.idle_for() >= self.idle))
                .map(|(k, _)| k.clone())
                .collect();
            keys.iter().filter_map(|k| sidecars.remove(k)).collect()
        };
        for sidecar in &gone {
            sidecar.shutdown(Duration::from_secs(2));
        }
        gone.len()
    }

    /// Stops them all.
    pub fn shutdown(&self) {
        let all: Vec<Arc<Sidecar>> = lock(&self.sidecars).drain().map(|(_, s)| s).collect();
        for sidecar in all {
            sidecar.shutdown(Duration::from_secs(2));
        }
    }
}

#[cfg(test)]
#[path = "sidecar_test.rs"]
mod tests;
