//! A JSON-RPC 2.0 peer over a program's standard input and output, one message a line, as the
//! Agent Client Protocol speaks it: both sides send requests, answers and notifications.
//!
//! What the program sends is handed to the handler on the thread that reads it, in order, so
//! a run of `session/update` notifications stays in order; a handler that must wait (for the
//! user) answers later from a thread of its own with [`Peer::respond`].

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_base::{CancellationToken, Error, Result};
use serde_json::{Value, json};

/// The protocol version spoken.
pub const PROTOCOL_VERSION: u64 = 1;

/// Error codes of the protocol.
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
pub const NOT_FOUND: i64 = -32002;

/// What the program sent that is not an answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Notification {
        method: String,
        params: Value,
    },
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    /// One that is no JSON-RPC, of a program with a way of its own.
    Other(Value),
    /// The program's output ended: it stopped.
    Closed,
}

/// Handles what the program sends.
pub type Handler = dyn Fn(&Peer, Incoming) + Send + Sync;

/// How to start the program.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Launch {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub cwd: Option<PathBuf>,
}

type Waiting = Mutex<HashMap<u64, Sender<Value>>>;

struct Shared {
    input: Mutex<Box<dyn Write + Send>>,
    waiting: Waiting,
    next: AtomicU64,
}

/// A connection to the program; clones are the same connection.
#[derive(Clone)]
pub struct Peer {
    shared: Arc<Shared>,
    child: Option<Arc<Mutex<Child>>>,
}

impl std::fmt::Debug for Peer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Peer").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The error of answer `message`, as `acp.error`.
fn error_of(error: &Value) -> Error {
    Error::new("acp.error")
        .with(
            "reason",
            error["message"]
                .as_str()
                .unwrap_or("unknown error")
                .to_string(),
        )
        .with("code", error["code"].as_i64().unwrap_or(0))
}

impl Peer {
    /// Starts the program `launch` names; `handler` gets what it sends.
    pub fn start(launch: &Launch, handler: Arc<Handler>) -> Result<Self> {
        // On Windows a command without an extension, such as `npx`, may be a script that only
        // the shell starts.
        let through_shell = cfg!(windows) && Path::new(&launch.command).extension().is_none();
        let mut command = if through_shell {
            let mut shell = Command::new("cmd");
            shell.arg("/C").arg(&launch.command);
            shell
        } else {
            Command::new(&launch.command)
        };
        devforge_base::programs::on_search_path(&mut command)
            .args(&launch.args)
            // Set where DevForge itself was started by such an agent: it would refuse to start.
            .env_remove("CLAUDECODE")
            .envs(&launch.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(cwd) = &launch.cwd {
            command.current_dir(cwd);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        // Its own group: many of these programs are a script that starts the real one.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let failed = |reason: String| {
            Error::new("acp.start-failed")
                .with("command", launch.command.clone())
                .with("reason", reason)
        };
        let mut child = command.spawn().map_err(|e| failed(e.to_string()))?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(failed("no standard input or output".into()));
        };
        let mut peer = Self::over(Box::new(input) as Box<dyn Write + Send>, output, handler)?;
        peer.child = Some(Arc::new(Mutex::new(child)));
        Ok(peer)
    }

    /// A peer writing to `input` and reading `output`, for a program already running (and for
    /// tests).
    pub fn over(
        input: Box<dyn Write + Send>,
        output: impl std::io::Read + Send + 'static,
        handler: Arc<Handler>,
    ) -> Result<Self> {
        let peer = Self {
            shared: Arc::new(Shared {
                input: Mutex::new(input),
                waiting: Mutex::default(),
                next: AtomicU64::new(1),
            }),
            child: None,
        };
        let reader = peer.clone();
        std::thread::Builder::new()
            .name("acp-read".into())
            .spawn(move || {
                for line in BufReader::new(output).lines() {
                    let Ok(line) = line else { break };
                    let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
                        continue;
                    };
                    reader.receive(message, handler.as_ref());
                }
                lock(&reader.shared.waiting).clear();
                handler(&reader, Incoming::Closed);
            })
            .map_err(|e| Error::new("acp.io").with("reason", e.to_string()))?;
        Ok(peer)
    }

    fn receive(&self, mut message: Value, handler: &Handler) {
        let id = message.get("id").cloned();
        match message
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_string)
        {
            Some(method) => {
                let params = message["params"].take();
                handler(
                    self,
                    match id {
                        Some(id) => Incoming::Request { id, method, params },
                        None => Incoming::Notification { method, params },
                    },
                );
            }
            None if id.is_none() => handler(self, Incoming::Other(message)),
            None => {
                if let Some(id) = id.as_ref().and_then(Value::as_u64)
                    && let Some(reply) = lock(&self.shared.waiting).remove(&id)
                {
                    let _ = reply.send(message);
                }
            }
        }
    }

    /// Sends `message` as it is.
    pub fn write(&self, message: &Value) -> Result<()> {
        let mut line = message.to_string();
        line.push('\n');
        let mut input = lock(&self.shared.input);
        input
            .write_all(line.as_bytes())
            .and_then(|()| input.flush())
            .map_err(|e| Error::new("acp.io").with("reason", e.to_string()))
    }

    /// Sends request `method` and waits for its result, at most `timeout` when given, or until
    /// `token` is cancelled.
    pub fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
        token: &CancellationToken,
    ) -> Result<Value> {
        let id = self.shared.next.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = mpsc::channel();
        lock(&self.shared.waiting).insert(id, reply);
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if let Err(error) = self.write(&message) {
            lock(&self.shared.waiting).remove(&id);
            return Err(error);
        }
        let until = timeout.map(|t| Instant::now() + t);
        loop {
            match answer.recv_timeout(Duration::from_millis(200)) {
                Ok(mut message) => {
                    return match message.get("error") {
                        Some(error) => Err(error_of(error)),
                        None => Ok(message["result"].take()),
                    };
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let late = until.is_some_and(|until| Instant::now() >= until);
                    if token.is_cancelled() || late {
                        lock(&self.shared.waiting).remove(&id);
                        return Err(if late {
                            Error::new("acp.timeout")
                                .with("seconds", timeout.map_or(0, |t| t.as_secs()))
                        } else {
                            Error::cancelled()
                        });
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Error::new("acp.exited")),
            }
        }
    }

    pub fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.write(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    /// Answers request `id` of the program: its result, or an error `(code, message)`.
    pub fn respond(&self, id: Value, answer: std::result::Result<Value, (i64, String)>) {
        let message = match answer {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, text)) => json!({ "jsonrpc": "2.0", "id": id,
                                         "error": { "code": code, "message": text } }),
        };
        let _ = self.write(&message);
    }

    /// Stops the program.
    pub fn stop(&self) {
        if let Some(child) = &self.child {
            let mut child = lock(child);
            if matches!(child.try_wait(), Ok(None)) {
                crate::executions::terminate(child.id(), true);
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// The lines of `text` from 1-based `line`, at most `limit` of them.
pub fn lines_of(text: &str, line: Option<u64>, limit: Option<u64>) -> String {
    let skip = usize::try_from(line.unwrap_or(1).max(1) - 1).unwrap_or(usize::MAX);
    if skip == 0 && limit.is_none() {
        return text.to_string();
    }
    let take = limit.map_or(usize::MAX, |l| usize::try_from(l).unwrap_or(usize::MAX));
    text.split_inclusive('\n').skip(skip).take(take).collect()
}

#[cfg(test)]
#[path = "acp_test.rs"]
mod tests;
