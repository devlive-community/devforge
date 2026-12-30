//! One running language server: started, initialized for a project's folder, asked and told
//! over its standard input and output, shut down.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::uri::file_uri;
use crate::wire::{self, read_message, write_message};

/// Stderr lines kept for when the server fails.
const STDERR_LINES: usize = 50;
/// How long a server may take to answer `shutdown` and then exit.
const GRACE: Duration = Duration::from_secs(3);
/// A request the server cannot serve now because the document changed meanwhile.
const CONTENT_MODIFIED: i64 = -32801;
/// A request the server dropped when asked to.
const REQUEST_CANCELLED: i64 = -32800;
/// A method the IDE does not serve.
const METHOD_NOT_FOUND: i64 = -32601;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// The program that is the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Added to this process's environment.
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
}

/// What to start and for which folder.
#[derive(Debug, Clone)]
pub struct ServerOptions {
    /// A name for messages and errors, such as the plugin's server id.
    pub name: String,
    pub command: ServerCommand,
    /// The project folder the server works on.
    pub root: PathBuf,
    /// The folders in it the server works on; none for all of it.
    pub folders: Vec<PathBuf>,
    /// The server's own `initializationOptions`.
    pub initialization_options: Value,
    /// How long `initialize` may take.
    pub start_timeout: Duration,
}

/// What the server tells and asks of the IDE. Calls come on the thread that reads the server's
/// output: they must return quickly.
pub trait ServerEvents: Send + Sync {
    /// A notification, such as `textDocument/publishDiagnostics`.
    fn notification(&self, _method: &str, _params: Value) {}

    /// The answer to `workspace/configuration`: one value per item asked for.
    fn configuration(&self, items: &[Value]) -> Vec<Value> {
        vec![Value::Null; items.len()]
    }

    /// The server's process ended, asked to or not.
    fn exited(&self) {}
}

/// Events nobody hears.
#[derive(Debug, Default, Clone, Copy)]
pub struct Unheard;

impl ServerEvents for Unheard {}

type Reply = Sender<Result<Value>>;

struct Shared {
    name: String,
    root: PathBuf,
    folders: Vec<PathBuf>,
    stdin: Mutex<Option<ChildStdin>>,
    pending: Mutex<Pending>,
    stderr: Mutex<VecDeque<String>>,
}

#[derive(Default)]
struct Pending {
    replies: HashMap<i64, (String, Reply)>,
    /// Why the connection ended; once set, nothing more is sent.
    closed: Option<Error>,
}

impl Shared {
    fn send(&self, message: &Value) -> Result<()> {
        let mut stdin = lock(&self.stdin);
        let stdin = stdin.as_mut().ok_or_else(|| self.exited())?;
        write_message(stdin, message)
    }

    fn exited(&self) -> Error {
        Error::new("lsp.exited").with("server", self.name.as_str())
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

/// A running language server.
pub struct LanguageServer {
    shared: Arc<Shared>,
    child: Mutex<Child>,
    next_id: AtomicI64,
    capabilities: Value,
}

impl std::fmt::Debug for LanguageServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanguageServer")
            .field("name", &self.shared.name)
            .finish_non_exhaustive()
    }
}

/// What the IDE can do, as `initialize` tells the server. Of a snippet the text is taken and
/// where its first stop is, so that a method comes with its parentheses.
pub fn client_capabilities() -> Value {
    json!({
        "general": { "positionEncodings": ["utf-16"] },
        "workspace": {
            "configuration": true,
            "workspaceFolders": true,
            "applyEdit": false,
            "fileOperations": { "willRename": true, "dynamicRegistration": false },
            "textDocumentContent": { "dynamicRegistration": false },
        },
        "textDocument": {
            "synchronization": { "didSave": true, "dynamicRegistration": false },
            "completion": {
                "contextSupport": true,
                "completionItem": {
                    "snippetSupport": true,
                    "documentationFormat": ["markdown", "plaintext"],
                    "deprecatedSupport": true,
                    "labelDetailsSupport": true,
                    "insertReplaceSupport": false,
                },
            },
            "hover": { "contentFormat": ["markdown", "plaintext"] },
            "signatureHelp": {
                "signatureInformation": {
                    "documentationFormat": ["markdown", "plaintext"],
                    "parameterInformation": { "labelOffsetSupport": true },
                    "activeParameterSupport": true,
                },
                "contextSupport": true,
            },
            "inlayHint": {},
            "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
            "definition": { "linkSupport": true },
            "implementation": { "linkSupport": true },
            "typeDefinition": { "linkSupport": true },
            "references": {},
            "typeHierarchy": {},
            "callHierarchy": {},
            "publishDiagnostics": { "relatedInformation": false, "versionSupport": true },
        },
        "window": { "workDoneProgress": true },
    })
}

fn workspace_folders(folders: &[PathBuf]) -> Value {
    let named = |folder: &PathBuf| json!({ "uri": file_uri(folder), "name": folder_name(folder) });
    folders.iter().map(named).collect()
}

fn folder_name(root: &Path) -> String {
    root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

impl LanguageServer {
    /// Starts the server and completes `initialize`; a server that fails to is killed.
    pub fn start(options: &ServerOptions, events: Arc<dyn ServerEvents>) -> Result<Self> {
        let spec = &options.command;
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
        let spawn_failed = |reason: String| {
            Error::new("lsp.spawn-failed")
                .with("server", options.name.as_str())
                .with("program", spec.program.display().to_string())
                .with("reason", reason)
        };
        let mut child = command.spawn().map_err(|e| spawn_failed(e.to_string()))?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(spawn_failed("missing pipes".into()));
        };
        let shared = Arc::new(Shared {
            name: options.name.clone(),
            root: options.root.clone(),
            folders: if options.folders.is_empty() {
                vec![options.root.clone()]
            } else {
                options.folders.clone()
            },
            stdin: Mutex::new(Some(stdin)),
            pending: Mutex::new(Pending::default()),
            stderr: Mutex::new(VecDeque::new()),
        });
        spawn_reader(Arc::clone(&shared), stdout, events)?;
        spawn_stderr(Arc::clone(&shared), stderr)?;
        let mut server = Self {
            shared,
            child: Mutex::new(child),
            next_id: AtomicI64::new(1),
            capabilities: Value::Null,
        };
        let root_uri = file_uri(&options.root);
        let params = json!({
            "processId": std::process::id(),
            "clientInfo": { "name": "DevForge", "version": env!("CARGO_PKG_VERSION") },
            "rootUri": root_uri,
            "rootPath": options.root.display().to_string(),
            "workspaceFolders": workspace_folders(&server.shared.folders),
            "capabilities": client_capabilities(),
            "initializationOptions": options.initialization_options,
        });
        let initialized = server
            .request("initialize", params, options.start_timeout)
            .and_then(|answer| server.notify("initialized", json!({})).map(|()| answer));
        match initialized {
            Ok(answer) => {
                server.capabilities = answer["capabilities"].clone();
                Ok(server)
            }
            Err(error) => {
                let stderr = server.recent_stderr().join("\n");
                server.kill();
                Err(Error::new("lsp.initialize-failed")
                    .with("server", options.name.as_str())
                    .with("stderr", stderr)
                    .caused_by(error))
            }
        }
    }

    pub fn name(&self) -> &str {
        &self.shared.name
    }

    /// The project folder the server works on.
    pub fn root(&self) -> &Path {
        &self.shared.root
    }

    /// The server's `capabilities`, as it answered `initialize`.
    pub fn capabilities(&self) -> &Value {
        &self.capabilities
    }

    /// Asks the server and waits at most `timeout`; on timeout the server is told
    /// `$/cancelRequest` and the call fails with `lsp.timeout`.
    pub fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = mpsc::channel();
        {
            let mut pending = lock(&self.shared.pending);
            if let Some(reason) = &pending.closed {
                return Err(reason.clone());
            }
            pending.replies.insert(id, (method.to_string(), reply));
        }
        if let Err(error) = self.shared.send(&wire::request(id, method, params)) {
            lock(&self.shared.pending).replies.remove(&id);
            return Err(error);
        }
        match answer.recv_timeout(timeout) {
            Ok(outcome) => outcome,
            Err(RecvTimeoutError::Timeout) => {
                lock(&self.shared.pending).replies.remove(&id);
                let _ = self.notify("$/cancelRequest", json!({ "id": id }));
                Err(Error::new("lsp.timeout")
                    .with("server", self.name())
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
        self.shared.send(&wire::notification(method, params))
    }

    pub fn is_running(&self) -> bool {
        lock(&self.child).try_wait().ok().flatten().is_none()
    }

    /// The last lines the server wrote to its standard error, oldest first.
    pub fn recent_stderr(&self) -> Vec<String> {
        lock(&self.shared.stderr).iter().cloned().collect()
    }

    /// Asks the server to shut down and exit; kills it if it has not exited in time.
    pub fn shutdown(&self) {
        let deadline = Instant::now() + GRACE;
        if self.is_running() {
            let _ = self.request("shutdown", Value::Null, GRACE);
            let _ = self.notify("exit", Value::Null);
        }
        lock(&self.shared.stdin).take();
        while Instant::now() < deadline {
            if !self.is_running() {
                self.shared.close(self.shared.exited());
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        tracing::warn!(
            server = self.name(),
            "a language server did not exit in time; killing it"
        );
        self.kill();
    }

    /// Kills the server at once.
    pub fn kill(&self) {
        lock(&self.shared.stdin).take();
        let mut child = lock(&self.child);
        let _ = child.kill();
        let _ = child.wait();
        self.shared.close(self.shared.exited());
    }
}

impl Drop for LanguageServer {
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
        .map_err(|e| Error::new("lsp.spawn-failed").with("reason", e.to_string()))
}

fn spawn_reader(
    shared: Arc<Shared>,
    stdout: impl Read + Send + 'static,
    events: Arc<dyn ServerEvents>,
) -> Result<()> {
    let name = format!("lsp {}", shared.name);
    spawn_thread(name, move || {
        let mut reader = BufReader::new(stdout);
        let reason = loop {
            match read_message(&mut reader) {
                Ok(Some(message)) => dispatch(&shared, events.as_ref(), message),
                Ok(None) => break shared.exited(),
                // A body that is not JSON is no reason to stop listening; a broken frame is.
                Err(error) if error.params().contains_key("detail") => {
                    tracing::warn!(server = shared.name, %error, "a language server sent a bad message");
                }
                Err(error) => break error,
            }
        };
        if reason.code() != "lsp.exited" {
            tracing::warn!(server = shared.name, error = %reason, "a language server broke the protocol");
            lock(&shared.stdin).take();
        }
        shared.close(shared.exited().caused_by(reason));
        events.exited();
    })
}

/// The answer to a request of the server.
fn answer(
    shared: &Shared,
    events: &dyn ServerEvents,
    method: &str,
    params: &Value,
) -> std::result::Result<Value, (i64, String)> {
    match method {
        "workspace/configuration" => {
            let items = params["items"].as_array().cloned().unwrap_or_default();
            Ok(Value::Array(events.configuration(&items)))
        }
        "workspace/workspaceFolders" => Ok(workspace_folders(&shared.folders)),
        "window/workDoneProgress/create"
        | "client/registerCapability"
        | "client/unregisterCapability"
        | "window/showMessageRequest" => Ok(Value::Null),
        "window/showDocument" => Ok(json!({ "success": false })),
        "workspace/applyEdit" => Ok(json!({ "applied": false })),
        _ => Err((METHOD_NOT_FOUND, format!("{method} is not supported"))),
    }
}

fn failure(shared: &Shared, method: &str, error: &Value) -> Error {
    let code = error["code"].as_i64().unwrap_or_default();
    let kind = match code {
        CONTENT_MODIFIED => "lsp.content-modified",
        REQUEST_CANCELLED => "lsp.cancelled",
        _ => "lsp.request-failed",
    };
    Error::new(kind)
        .with("server", shared.name.as_str())
        .with("method", method)
        .with("code", code)
        .with("message", error["message"].as_str().unwrap_or_default())
}

fn dispatch(shared: &Shared, events: &dyn ServerEvents, mut message: Value) {
    let method = message["method"].as_str().map(str::to_string);
    let params = message
        .get_mut("params")
        .map(Value::take)
        .unwrap_or_default();
    match (message.get("id").cloned(), method) {
        // An answer to one of ours.
        (Some(id), None) => {
            let Some(id) = id.as_i64() else {
                return;
            };
            let waiting = lock(&shared.pending).replies.remove(&id);
            if let Some((method, reply)) = waiting {
                let outcome = match message.get("error") {
                    Some(error) if !error.is_null() => Err(failure(shared, &method, error)),
                    _ => Ok(message
                        .get_mut("result")
                        .map(Value::take)
                        .unwrap_or_default()),
                };
                let _ = reply.send(outcome);
            }
        }
        (None, Some(method)) => events.notification(&method, params),
        (Some(id), Some(method)) => {
            let outcome = answer(shared, events, &method, &params);
            if let Err(error) = shared.send(&wire::response(id, outcome)) {
                tracing::debug!(server = shared.name, %error, "a language server's request went unanswered");
            }
        }
        (None, None) => {}
    }
}

fn spawn_stderr(shared: Arc<Shared>, stderr: impl Read + Send + 'static) -> Result<()> {
    let name = format!("lsp-stderr {}", shared.name);
    spawn_thread(name, move || {
        let mut reader = BufReader::new(stderr);
        let mut line = Vec::new();
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&line).trim_end().to_string();
                    tracing::debug!(server = shared.name, "{text}");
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
