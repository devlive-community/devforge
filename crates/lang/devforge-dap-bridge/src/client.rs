//! One debug adapter: started as a program the IDE talks to over its standard input and
//! output, or reached on a port it listens on; initialized, asked and closed.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::wire::{self, read_message, write_message};

/// Stderr lines kept for when the adapter fails.
const STDERR_LINES: usize = 50;
/// How often reaching a port is tried again while the adapter starts listening.
const CONNECT_RETRY: Duration = Duration::from_millis(100);
/// How long a started or reached adapter may take to answer `initialize`, which asks nothing of
/// the program: one that is silent for longer is broken.
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(20);

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// The program that is the adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Added to this process's environment.
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
}

/// How the adapter is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connection {
    /// Started, and spoken to over its standard input and output.
    Spawn(AdapterCommand),
    /// Already running, listening on `host:port`; tried until the start timeout.
    Connect { host: String, port: u16 },
}

/// What to reach and how long it may take.
#[derive(Debug, Clone)]
pub struct AdapterOptions {
    /// A name for messages and errors, such as the plugin's adapter id.
    pub name: String,
    pub connection: Connection,
    /// The protocol's `adapterID`, such as `java`.
    pub adapter_id: String,
    /// How long reaching the adapter and `initialize` may take.
    pub start_timeout: Duration,
}

/// What the adapter tells the IDE. Calls come on the thread that reads the adapter's output:
/// they must return quickly.
pub trait AdapterEvents: Send + Sync {
    /// An event, such as `stopped`.
    fn event(&self, _event: &str, _body: Value) {}

    /// The connection ended, asked to or not.
    fn exited(&self) {}
}

type Reply = Sender<Result<Value>>;

struct Shared {
    name: String,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    pending: Mutex<Pending>,
    stderr: Mutex<VecDeque<String>>,
    next_seq: AtomicI64,
}

#[derive(Default)]
struct Pending {
    replies: HashMap<i64, (String, Reply)>,
    /// Why the connection ended; once set, nothing more is sent.
    closed: Option<Error>,
}

impl Shared {
    fn seq(&self) -> i64 {
        self.next_seq.fetch_add(1, Ordering::Relaxed)
    }

    fn send(&self, message: &Value) -> Result<()> {
        let mut writer = lock(&self.writer);
        let writer = writer.as_mut().ok_or_else(|| self.exited())?;
        write_message(writer, message)
    }

    fn exited(&self) -> Error {
        Error::new("dap.exited").with("adapter", self.name.as_str())
    }

    fn close(&self, reason: Error) {
        let replies = {
            let mut pending = lock(&self.pending);
            pending.closed.get_or_insert(reason.clone());
            std::mem::take(&mut pending.replies)
        };
        for (_, (_, reply)) in replies {
            let _ = reply.send(Err(reason.clone()));
        }
    }
}

/// A request sent and not yet answered.
#[derive(Debug)]
pub struct Answer {
    adapter: String,
    command: String,
    receiver: Receiver<Result<Value>>,
}

impl Answer {
    /// Its body, waiting at most `timeout`.
    pub fn wait(self, timeout: Duration) -> Result<Value> {
        match self.receiver.recv_timeout(timeout) {
            Ok(outcome) => outcome,
            Err(RecvTimeoutError::Timeout) => Err(Error::new("dap.timeout")
                .with("adapter", self.adapter)
                .with("command", self.command)
                .with(
                    "millis",
                    u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
                )),
            Err(RecvTimeoutError::Disconnected) => {
                Err(Error::new("dap.exited").with("adapter", self.adapter))
            }
        }
    }

    /// Its body if it has come, without waiting.
    pub fn ready(&self) -> Option<Result<Value>> {
        self.receiver.try_recv().ok()
    }
}

/// A debug adapter the IDE is connected to.
pub struct DebugAdapter {
    shared: Arc<Shared>,
    child: Mutex<Option<Child>>,
    socket: Option<TcpStream>,
    capabilities: Value,
}

impl std::fmt::Debug for DebugAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DebugAdapter")
            .field("name", &self.shared.name)
            .finish_non_exhaustive()
    }
}

/// What the IDE does, as `initialize` tells the adapter.
pub fn initialize_arguments(adapter_id: &str) -> Value {
    json!({
        "clientID": "devforge",
        "clientName": "DevForge",
        "adapterID": adapter_id,
        "linesStartAt1": true,
        "columnsStartAt1": true,
        "pathFormat": "path",
        "supportsVariableType": true,
        "supportsVariablePaging": false,
        "supportsRunInTerminalRequest": false,
        "supportsMemoryReferences": false,
        "supportsProgressReporting": false,
        "supportsInvalidatedEvent": false,
        "supportsStartDebuggingRequest": false,
    })
}

fn connect(name: &str, host: &str, port: u16, deadline: Instant) -> Result<TcpStream> {
    let failed = |reason: String| {
        Error::new("dap.connect-failed")
            .with("adapter", name)
            .with("address", format!("{host}:{port}"))
            .with("reason", reason)
    };
    loop {
        let addresses = (host, port)
            .to_socket_addrs()
            .map_err(|e| failed(e.to_string()))?;
        let mut last = String::from("no address");
        for address in addresses {
            let left = deadline.saturating_duration_since(Instant::now());
            match TcpStream::connect_timeout(&address, left.max(Duration::from_millis(10))) {
                Ok(stream) => return Ok(stream),
                Err(error) => last = error.to_string(),
            }
        }
        if Instant::now() + CONNECT_RETRY >= deadline {
            return Err(failed(last));
        }
        thread::sleep(CONNECT_RETRY);
    }
}

type Streams = (
    Box<dyn Read + Send>,
    Box<dyn Write + Send>,
    Option<Child>,
    Option<TcpStream>,
);

fn open(options: &AdapterOptions, deadline: Instant) -> Result<Streams> {
    match &options.connection {
        Connection::Spawn(spec) => {
            let mut command = Command::new(&spec.program);
            devforge_base::programs::on_search_path(&mut command)
                .args(&spec.args)
                .envs(spec.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
                .current_dir(&spec.cwd)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                command.creation_flags(CREATE_NO_WINDOW);
            }
            let failed = |reason: String| {
                Error::new("dap.spawn-failed")
                    .with("adapter", options.name.as_str())
                    .with("program", spec.program.display().to_string())
                    .with("reason", reason)
            };
            let mut child = command.spawn().map_err(|e| failed(e.to_string()))?;
            let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
                let _ = child.kill();
                let _ = child.wait();
                return Err(failed("missing pipes".into()));
            };
            Ok((Box::new(stdout), Box::new(stdin), Some(child), None))
        }
        Connection::Connect { host, port } => {
            let stream = connect(&options.name, host, *port, deadline)?;
            let _ = stream.set_nodelay(true);
            let reader = stream
                .try_clone()
                .map_err(|e| Error::new("dap.connect-failed").with("reason", e.to_string()))?;
            let writer = stream
                .try_clone()
                .map_err(|e| Error::new("dap.connect-failed").with("reason", e.to_string()))?;
            Ok((Box::new(reader), Box::new(writer), None, Some(stream)))
        }
    }
}

impl DebugAdapter {
    /// Reaches the adapter and completes `initialize`; one that fails to is let go.
    pub fn start(options: &AdapterOptions, events: Arc<dyn AdapterEvents>) -> Result<Self> {
        let deadline = Instant::now() + options.start_timeout;
        let (reader, writer, mut child, socket) = open(options, deadline)?;
        let shared = Arc::new(Shared {
            name: options.name.clone(),
            writer: Mutex::new(Some(writer)),
            pending: Mutex::new(Pending::default()),
            stderr: Mutex::new(VecDeque::new()),
            next_seq: AtomicI64::new(1),
        });
        if let Some(stderr) = child.as_mut().and_then(|c| c.stderr.take()) {
            spawn_stderr(Arc::clone(&shared), stderr)?;
        }
        spawn_reader(Arc::clone(&shared), reader, events)?;
        let mut adapter = Self {
            shared,
            child: Mutex::new(child),
            socket,
            capabilities: Value::Null,
        };
        let left = deadline.saturating_duration_since(Instant::now());
        match adapter.request(
            "initialize",
            initialize_arguments(&options.adapter_id),
            left.clamp(Duration::from_millis(10), INITIALIZE_TIMEOUT),
        ) {
            Ok(capabilities) => {
                adapter.capabilities = capabilities;
                Ok(adapter)
            }
            Err(error) => {
                let stderr = adapter.recent_stderr().join("\n");
                adapter.close();
                Err(Error::new("dap.initialize-failed")
                    .with("adapter", options.name.as_str())
                    .with("stderr", stderr)
                    .caused_by(error))
            }
        }
    }

    pub fn name(&self) -> &str {
        &self.shared.name
    }

    /// What the adapter can do, as it answered `initialize`.
    pub fn capabilities(&self) -> &Value {
        &self.capabilities
    }

    /// Whether the adapter says it can do `capability`, such as `supportsConfigurationDoneRequest`.
    pub fn supports(&self, capability: &str) -> bool {
        self.capabilities[capability].as_bool().unwrap_or(false)
    }

    /// Sends a request; its answer comes later.
    pub fn send(&self, command: &str, arguments: Value) -> Result<Answer> {
        let seq = self.shared.seq();
        let (reply, receiver) = mpsc::channel();
        {
            let mut pending = lock(&self.shared.pending);
            if let Some(reason) = &pending.closed {
                return Err(reason.clone());
            }
            pending.replies.insert(seq, (command.to_string(), reply));
        }
        if let Err(error) = self.shared.send(&wire::request(seq, command, arguments)) {
            lock(&self.shared.pending).replies.remove(&seq);
            return Err(error);
        }
        Ok(Answer {
            adapter: self.shared.name.clone(),
            command: command.to_string(),
            receiver,
        })
    }

    /// Asks the adapter and waits at most `timeout` for the answer's body.
    pub fn request(&self, command: &str, arguments: Value, timeout: Duration) -> Result<Value> {
        self.send(command, arguments)?.wait(timeout)
    }

    /// Whether the connection is still open.
    pub fn is_connected(&self) -> bool {
        lock(&self.shared.pending).closed.is_none()
    }

    /// The last lines the adapter wrote to its standard error, oldest first.
    pub fn recent_stderr(&self) -> Vec<String> {
        lock(&self.shared.stderr).iter().cloned().collect()
    }

    /// Lets the adapter go at once: closes the connection and ends the program if the IDE
    /// started it.
    pub fn close(&self) {
        lock(&self.shared.writer).take();
        if let Some(socket) = &self.socket {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
        if let Some(mut child) = lock(&self.child).take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.shared.close(self.shared.exited());
    }

    /// Waits at most `timeout` for a program the IDE started to end on its own, then ends it.
    pub fn close_within(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        lock(&self.shared.writer).take();
        loop {
            let ended = lock(&self.child)
                .as_mut()
                .is_none_or(|c| c.try_wait().ok().flatten().is_some());
            if ended || Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        self.close();
    }
}

impl Drop for DebugAdapter {
    fn drop(&mut self) {
        self.close();
    }
}

fn spawn_thread(name: String, body: impl FnOnce() + Send + 'static) -> Result<()> {
    thread::Builder::new()
        .name(name)
        .spawn(body)
        .map(drop)
        .map_err(|e| Error::new("dap.spawn-failed").with("reason", e.to_string()))
}

fn spawn_reader(
    shared: Arc<Shared>,
    source: impl Read + Send + 'static,
    events: Arc<dyn AdapterEvents>,
) -> Result<()> {
    let name = format!("dap {}", shared.name);
    spawn_thread(name, move || {
        let mut reader = BufReader::new(source);
        let reason = loop {
            match read_message(&mut reader) {
                Ok(Some(message)) => dispatch(&shared, events.as_ref(), message),
                Ok(None) => break shared.exited(),
                // A body that is not JSON is no reason to stop listening; a broken frame is.
                Err(error) if error.params().contains_key("detail") => {
                    tracing::warn!(adapter = shared.name, %error, "a debug adapter sent a bad message");
                }
                Err(error) => break error,
            }
        };
        if reason.code() != "dap.exited" {
            tracing::warn!(adapter = shared.name, error = %reason, "a debug adapter broke the protocol");
        }
        lock(&shared.writer).take();
        shared.close(shared.exited().caused_by(reason));
        events.exited();
    })
}

/// A failed response's message: the adapter's `error.format` with its variables, else its
/// short `message`.
fn failure_message(message: &Value) -> String {
    let error = &message["body"]["error"];
    if let Some(format) = error["format"].as_str() {
        let mut text = format.to_string();
        if let Some(variables) = error["variables"].as_object() {
            for (name, value) in variables {
                let value = value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_string);
                text = text.replace(&format!("{{{name}}}"), &value);
            }
        }
        return text;
    }
    message["message"].as_str().unwrap_or_default().to_string()
}

fn dispatch(shared: &Shared, events: &dyn AdapterEvents, mut message: Value) {
    match message["type"].as_str() {
        Some("response") => {
            let Some(seq) = message["request_seq"].as_i64() else {
                return;
            };
            let waiting = lock(&shared.pending).replies.remove(&seq);
            if let Some((command, reply)) = waiting {
                let outcome = if message["success"].as_bool().unwrap_or(false) {
                    Ok(message.get_mut("body").map(Value::take).unwrap_or_default())
                } else {
                    Err(Error::new("dap.request-failed")
                        .with("adapter", shared.name.as_str())
                        .with("command", command)
                        .with("message", failure_message(&message)))
                };
                let _ = reply.send(outcome);
            }
        }
        Some("event") => {
            let event = message["event"].as_str().unwrap_or_default().to_string();
            let body = message.get_mut("body").map(Value::take).unwrap_or_default();
            events.event(&event, body);
        }
        Some("request") => {
            // Nothing the IDE serves yet: `runInTerminal` and `startDebugging` are not
            // offered in `initialize`.
            let command = message["command"].as_str().unwrap_or_default();
            let seq = message["seq"].as_i64().unwrap_or_default();
            let answer = wire::response(
                shared.seq(),
                seq,
                command,
                Err(format!("{command} is not supported")),
            );
            if let Err(error) = shared.send(&answer) {
                tracing::debug!(adapter = shared.name, %error, "a debug adapter's request went unanswered");
            }
        }
        _ => {}
    }
}

fn spawn_stderr(shared: Arc<Shared>, stderr: impl Read + Send + 'static) -> Result<()> {
    let name = format!("dap-stderr {}", shared.name);
    spawn_thread(name, move || {
        let mut reader = BufReader::new(stderr);
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&line).trim_end().to_string();
                    tracing::debug!(adapter = shared.name, "{text}");
                    let mut recent = lock(&shared.stderr);
                    if recent.len() == STDERR_LINES {
                        recent.pop_front();
                    }
                    recent.push_back(text);
                }
            }
        }
    })
}

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;
