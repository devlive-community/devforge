//! A running process plugin: request correlation, the plugin's calls into the host, stderr
//! capture and shutdown.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use devforge_base::{Error, PluginId, Result};
use serde_json::{Value, json};

use crate::launch::{LaunchSpec, PROTOCOL_VERSION};
use devforge_process_sdk::{RpcError, RpcId, RpcMessage, read_frame, write_frame};

/// Stderr lines kept for crash reports.
const STDERR_LINES: usize = 50;
/// The longest a plugin's window waits for its code, which has nearer limits where it knows them.
const UI_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// Serves what a plugin asks of the host. Requests run on their own thread; notifications run
/// on the reader thread and must return quickly.
pub trait HostHandler: Send + Sync {
    fn request(&self, _plugin: &PluginId, method: &str, _params: Value) -> Result<Value> {
        Err(Error::new("process.rpc.method-not-found").with("method", method))
    }

    fn notification(&self, _plugin: &PluginId, _method: &str, _params: Value) {}
}

/// A host that serves nothing.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoHost;

impl HostHandler for NoHost {}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

type Reply = Sender<Result<Value>>;

/// State shared with the reader thread.
struct Shared {
    plugin: PluginId,
    stdin: Mutex<Option<ChildStdin>>,
    pending: Mutex<Pending>,
    stderr: Mutex<VecDeque<String>>,
}

#[derive(Default)]
struct Pending {
    replies: HashMap<i64, Reply>,
    /// Why the connection ended; set once, after which no request is accepted.
    closed: Option<Error>,
}

impl Shared {
    fn send(&self, message: &RpcMessage) -> Result<()> {
        let mut stdin = lock(&self.stdin);
        let stdin = stdin.as_mut().ok_or_else(|| self.exited())?;
        write_frame(stdin, &message.encode())
    }

    fn exited(&self) -> Error {
        Error::new("process.exited").with("plugin", self.plugin.as_str())
    }

    /// Fails every waiting request and refuses new ones.
    fn close(&self, reason: Error) {
        let replies = {
            let mut pending = lock(&self.pending);
            pending.closed.get_or_insert(reason.clone());
            std::mem::take(&mut pending.replies)
        };
        for (_, reply) in replies {
            let _ = reply.send(Err(reason.clone()));
        }
    }
}

/// One running process plugin.
pub struct ProcessPlugin {
    shared: Arc<Shared>,
    child: Mutex<Child>,
    next_id: AtomicI64,
    timeout: Duration,
    grace: Duration,
    /// The plugin's `initialize` result.
    info: Value,
}

impl std::fmt::Debug for ProcessPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessPlugin")
            .field("plugin", &self.shared.plugin)
            .finish_non_exhaustive()
    }
}

impl ProcessPlugin {
    /// Starts the process and completes `initialize`. A process that fails to initialize is
    /// killed.
    pub fn launch(spec: &LaunchSpec, host: Arc<dyn HostHandler>) -> Result<Self> {
        let mut command = Command::new(&spec.program);
        command
            .args(&spec.args)
            .current_dir(&spec.cwd)
            .env_clear()
            .envs(spec.environment())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|e| {
            Error::new("process.spawn.failed")
                .with("plugin", spec.plugin.as_str())
                .with("program", spec.program.display().to_string())
                .with("reason", e.to_string())
        })?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::new("process.spawn.failed")
                .with("plugin", spec.plugin.as_str())
                .with("reason", "missing pipes"));
        };
        let shared = Arc::new(Shared {
            plugin: spec.plugin.clone(),
            stdin: Mutex::new(Some(stdin)),
            pending: Mutex::new(Pending::default()),
            stderr: Mutex::new(VecDeque::new()),
        });
        spawn_reader(Arc::clone(&shared), stdout, host)?;
        spawn_stderr(Arc::clone(&shared), stderr)?;

        let mut plugin = Self {
            shared,
            child: Mutex::new(child),
            next_id: AtomicI64::new(1),
            timeout: spec.timeout,
            grace: spec.grace,
            info: Value::Null,
        };
        let hello = json!({
            "pluginId": spec.plugin.as_str(),
            "protocolVersion": PROTOCOL_VERSION,
            "host": { "name": "devforge", "version": env!("CARGO_PKG_VERSION") },
        });
        let initialized = plugin
            .request("initialize", hello)
            .and_then(|info| plugin.notify("initialized", json!({})).map(|()| info));
        match initialized {
            Ok(info) => {
                plugin.info = info;
                Ok(plugin)
            }
            Err(error) => {
                plugin.kill();
                Err(Error::new("process.initialize.failed")
                    .with("plugin", spec.plugin.as_str())
                    .caused_by(error))
            }
        }
    }

    pub fn id(&self) -> &PluginId {
        &self.shared.plugin
    }

    /// What the plugin answered to `initialize`.
    pub fn info(&self) -> &Value {
        &self.info
    }

    /// Sends a request and waits for the answer under the default timeout.
    pub fn request(&self, method: &str, params: Value) -> Result<Value> {
        self.request_within(self.timeout, method, params)
    }

    /// Sends a request and waits at most `timeout`. On timeout the plugin is sent
    /// `$/cancelRequest` and the call fails with `process.request.timeout`.
    pub fn request_within(&self, timeout: Duration, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = mpsc::channel();
        {
            let mut pending = lock(&self.shared.pending);
            if let Some(reason) = &pending.closed {
                return Err(reason.clone());
            }
            pending.replies.insert(id, reply);
        }
        if let Err(error) = self.shared.send(&RpcMessage::request(id, method, params)) {
            lock(&self.shared.pending).replies.remove(&id);
            return Err(error);
        }
        match answer.recv_timeout(timeout) {
            Ok(outcome) => outcome,
            Err(RecvTimeoutError::Timeout) => {
                lock(&self.shared.pending).replies.remove(&id);
                let _ = self.notify("$/cancelRequest", json!({ "id": id }));
                Err(Error::new("process.request.timeout")
                    .with("plugin", self.id().as_str())
                    .with("method", method)
                    .with(
                        "millis",
                        u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
                    ))
            }
            Err(RecvTimeoutError::Disconnected) => Err(self.shared.exited()),
        }
    }

    pub fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.shared.send(&RpcMessage::notification(method, params))
    }

    pub fn activate(&self) -> Result<()> {
        self.request("plugin/activate", json!({})).map(drop)
    }

    pub fn deactivate(&self) -> Result<()> {
        self.request("plugin/deactivate", json!({})).map(drop)
    }

    pub fn handle_command(&self, id: &str, args: &Value) -> Result<Value> {
        self.request("plugin/handleCommand", json!({ "id": id, "args": args }))
    }

    pub fn handle_event(&self, topic: &str, event: &Value) -> Result<()> {
        self.notify(
            "plugin/handleEvent",
            json!({ "topic": topic, "event": event }),
        )
    }

    /// What a window of the plugin's asks for. The user waits for it and sees that it goes on, so
    /// it may take long: a query, an export, a download the plugin needs first.
    pub fn ui_request(&self, caller: &Value, method: &str, params: &Value) -> Result<Value> {
        self.request_within(
            UI_TIMEOUT,
            "plugin/uiRequest",
            json!({ "caller": caller, "method": method, "params": params }),
        )
    }

    pub fn view_page(&self, caller: &Value, provider: &str, request: &Value) -> Result<Value> {
        self.request(
            "plugin/viewPage",
            json!({ "caller": caller, "provider": provider, "request": request }),
        )
    }

    pub fn call_extension(
        &self,
        implementation: &str,
        method: &str,
        args: &Value,
    ) -> Result<Value> {
        self.request(
            "plugin/callExtension",
            json!({ "implementation": implementation, "method": method, "args": args }),
        )
    }

    /// [`Self::call_extension`], waiting at most `timeout`.
    pub fn call_extension_within(
        &self,
        implementation: &str,
        method: &str,
        args: &Value,
        timeout: Duration,
    ) -> Result<Value> {
        self.request_within(
            timeout,
            "plugin/callExtension",
            json!({ "implementation": implementation, "method": method, "args": args }),
        )
    }

    /// Calls a service the plugin declares for `caller` (`{plugin, dir}`), waiting at most
    /// `timeout`.
    pub fn call_service(
        &self,
        implementation: &str,
        method: &str,
        args: &Value,
        caller: &Value,
        timeout: Duration,
    ) -> Result<Value> {
        self.request_within(
            timeout,
            "plugin/callService",
            json!({
                "implementation": implementation,
                "method": method,
                "args": args,
                "caller": caller,
            }),
        )
    }

    /// State to hand to the next instance; `None` when the plugin keeps none.
    pub fn export_state(&self) -> Result<Option<Value>> {
        self.request("plugin/exportState", json!({}))
            .map(|state| (!state.is_null()).then_some(state))
    }

    pub fn import_state(&self, state: &Value) -> Result<()> {
        self.request("plugin/importState", json!({ "state": state }))
            .map(drop)
    }

    /// The exit status once the process has ended.
    pub fn exit_status(&self) -> Option<ExitStatus> {
        lock(&self.child).try_wait().ok().flatten()
    }

    pub fn is_running(&self) -> bool {
        self.exit_status().is_none()
    }

    /// The last stderr lines, oldest first.
    pub fn recent_stderr(&self) -> Vec<String> {
        lock(&self.shared.stderr).iter().cloned().collect()
    }

    /// Asks the plugin to shut down and exit; kills it if it has not exited within the grace
    /// period. Returns the exit status, `None` if even killing it failed.
    pub fn shutdown(&self) -> Option<ExitStatus> {
        let deadline = Instant::now() + self.grace;
        if self.is_running() {
            let _ = self.request_within(self.grace, "shutdown", Value::Null);
            let _ = self.notify("exit", Value::Null);
        }
        // Closing stdin ends plugins that wait for more input.
        lock(&self.shared.stdin).take();
        while Instant::now() < deadline {
            if let Some(status) = self.exit_status() {
                self.shared.close(self.shared.exited());
                return Some(status);
            }
            thread::sleep(Duration::from_millis(10));
        }
        tracing::warn!(plugin = %self.id(), "process plugin did not exit in time; killing it");
        self.kill()
    }

    /// Kills the process at once and reaps it.
    pub fn kill(&self) -> Option<ExitStatus> {
        lock(&self.shared.stdin).take();
        let mut child = lock(&self.child);
        let _ = child.kill();
        let status = child.wait().ok();
        self.shared.close(self.shared.exited());
        status
    }
}

impl Drop for ProcessPlugin {
    fn drop(&mut self) {
        if self.is_running() {
            self.kill();
        }
    }
}

fn spawn_thread(name: String, body: impl FnOnce() + Send + 'static) -> Result<()> {
    thread::Builder::new()
        .name(name)
        .spawn(body)
        .map(drop)
        .map_err(|e| Error::new("process.spawn.failed").with("reason", e.to_string()))
}

/// Reads frames until the stream ends; a peer that breaks the protocol is cut off.
fn spawn_reader(
    shared: Arc<Shared>,
    stdout: impl Read + Send + 'static,
    host: Arc<dyn HostHandler>,
) -> Result<()> {
    let name = format!("plugin-rpc {}", shared.plugin);
    spawn_thread(name, move || {
        let mut reader = BufReader::new(stdout);
        let reason = loop {
            let frame = match read_frame(&mut reader) {
                Ok(Some(frame)) => frame,
                Ok(None) => break shared.exited(),
                Err(error) => break error,
            };
            match RpcMessage::decode(&frame) {
                Ok(message) => dispatch(&shared, &host, message),
                Err(error) => break error,
            }
        };
        if reason.code() != "process.exited" {
            tracing::warn!(plugin = %shared.plugin, error = %reason, "process plugin broke the protocol");
            // Nothing more can be read reliably: stop talking to it.
            lock(&shared.stdin).take();
        }
        shared.close(
            Error::new("process.exited")
                .with("plugin", shared.plugin.as_str())
                .caused_by(reason),
        );
    })
}

fn dispatch(shared: &Arc<Shared>, host: &Arc<dyn HostHandler>, message: RpcMessage) {
    match message {
        RpcMessage::Response { id, outcome } => {
            let Some(RpcId::Number(id)) = id else {
                tracing::warn!(plugin = %shared.plugin, "process plugin answered an unknown request");
                return;
            };
            let reply = lock(&shared.pending).replies.remove(&id);
            if let Some(reply) = reply {
                let _ = reply.send(outcome.map_err(RpcError::into_error));
            }
        }
        RpcMessage::Notification { method, params } => {
            if method != "$/cancelRequest" {
                host.notification(&shared.plugin, &method, params);
            }
        }
        RpcMessage::Request { id, method, params } => {
            let shared = Arc::clone(shared);
            let host = Arc::clone(host);
            let name = format!("plugin-call {}", shared.plugin);
            let spawned = spawn_thread(name, {
                let shared = Arc::clone(&shared);
                let id = id.clone();
                move || {
                    let outcome = host.request(&shared.plugin, &method, params);
                    let _ = shared.send(&RpcMessage::response(id, outcome));
                }
            });
            if let Err(error) = spawned {
                let _ = shared.send(&RpcMessage::response(id, Err(error)));
            }
        }
    }
}

/// Logs stderr line by line and keeps the most recent lines.
fn spawn_stderr(shared: Arc<Shared>, stderr: impl Read + Send + 'static) -> Result<()> {
    let name = format!("plugin-stderr {}", shared.plugin);
    spawn_thread(name, move || {
        let mut reader = BufReader::new(stderr);
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&line).trim_end().to_string();
                    tracing::info!(plugin = %shared.plugin, "{text}");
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
#[path = "connection_test.rs"]
mod tests;
