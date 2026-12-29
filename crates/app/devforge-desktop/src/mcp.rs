//! A client of the Model Context Protocol: it connects to an MCP server, over its standard
//! input and output (a program it starts) or over HTTP, lists and calls the server's tools, and
//! reads its resources and prompts.
//!
//! Messages are JSON-RPC 2.0. Over stdio each is one line; over HTTP each request is a POST
//! answered with JSON or with server-sent events carrying the answer, the session named by the
//! `Mcp-Session-Id` header. The server's own requests are answered (`ping`) or refused.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devforge_base::{CancellationToken, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The protocol version asked for; a server answers with the one it speaks.
pub const PROTOCOL_VERSION: &str = "2025-06-18";
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(30);
const LIST_TIMEOUT: Duration = Duration::from_secs(30);
/// The most of a tool's answer kept, in characters.
const RESULT_CHARS: usize = 100_000;

/// How messages reach a server.
pub trait Transport: Send + Sync {
    /// Sends request `message` (whose id is `id`) and waits at most `timeout` for its answer,
    /// the whole response message, or until `token` is cancelled.
    fn request(
        &self,
        id: u64,
        message: &Value,
        timeout: Duration,
        token: &CancellationToken,
    ) -> Result<Value>;
    /// Sends a notification.
    fn notify(&self, message: &Value) -> Result<()>;
    /// Whether the server said, since this was asked last, that what it offers changed.
    fn changed(&self) -> bool {
        false
    }
    /// Whether nothing can be sent any more: the server has to be connected again.
    fn ended(&self) -> bool {
        false
    }
}

/// Whether `message` says that what the server offers changed.
fn tells_change(message: &Value) -> bool {
    message["method"]
        .as_str()
        .is_some_and(|m| m.starts_with("notifications/") && m.ends_with("/list_changed"))
}

/// A tool a server offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTool {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default = "empty_schema")]
    pub input_schema: Value,
}

/// A resource a server offers.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct McpResource {
    pub uri: String,
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
}

/// A prompt a server offers.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct McpPrompt {
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub arguments: Vec<McpArgument>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct McpArgument {
    pub name: String,
    #[serde(default)]
    pub required: bool,
}

fn empty_schema() -> Value {
    json!({ "type": "object", "properties": {} })
}

/// What a tool answered: its text, and whether it is an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub text: String,
    pub is_error: bool,
}

/// A connection to a server, once it is initialized.
pub struct Client {
    transport: Box<dyn Transport>,
    next: AtomicU64,
    /// The server's name and version, as it gave them.
    pub server: Option<String>,
    /// What it can do, as it said.
    capabilities: Value,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("server", &self.server)
            .finish_non_exhaustive()
    }
}

/// The result of response `message`, or its error as `mcp.error`.
fn result_of(message: Value) -> Result<Value> {
    if let Some(error) = message.get("error") {
        return Err(Error::new("mcp.error")
            .with(
                "reason",
                error["message"]
                    .as_str()
                    .unwrap_or("unknown error")
                    .to_string(),
            )
            .with("code", error["code"].as_i64().unwrap_or(0)));
    }
    Ok(message.get("result").cloned().unwrap_or(Value::Null))
}

impl Client {
    /// Connects over `transport`: initializes the session.
    pub fn connect(transport: Box<dyn Transport>) -> Result<Self> {
        let mut client = Self {
            transport,
            next: AtomicU64::new(1),
            server: None,
            capabilities: Value::Null,
        };
        let answer = client.call(
            &CancellationToken::new(),
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "DevForge", "version": env!("CARGO_PKG_VERSION") },
            }),
            INITIALIZE_TIMEOUT,
        )?;
        client.capabilities = answer["capabilities"].clone();
        client.server =
            answer["serverInfo"]["name"]
                .as_str()
                .map(|name| match answer["serverInfo"]["version"].as_str() {
                    Some(version) => format!("{name} {version}"),
                    None => name.to_string(),
                });
        client.transport.notify(&json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized",
        }))?;
        Ok(client)
    }

    fn call(
        &self,
        token: &CancellationToken,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        match self.transport.request(id, &message, timeout, token) {
            Ok(answer) => result_of(answer),
            Err(error) => {
                if error.is_cancelled() || error.code() == "mcp.timeout" {
                    // The server may stop the work no one waits for any more.
                    let _ = self.transport.notify(&json!({
                        "jsonrpc": "2.0",
                        "method": "notifications/cancelled",
                        "params": { "requestId": id },
                    }));
                }
                Err(error)
            }
        }
    }

    /// The server's tools.
    pub fn tools(&self) -> Result<Vec<McpTool>> {
        self.every("tools/list", "tools")
    }

    /// The server's resources; none when it has no such thing.
    pub fn resources(&self) -> Result<Vec<McpResource>> {
        if self.capabilities["resources"].is_null() {
            return Ok(Vec::new());
        }
        self.every("resources/list", "resources")
    }

    /// The server's prompts; none when it has no such thing.
    pub fn prompts(&self) -> Result<Vec<McpPrompt>> {
        if self.capabilities["prompts"].is_null() {
            return Ok(Vec::new());
        }
        self.every("prompts/list", "prompts")
    }

    /// The text of the resource at `uri`; empty when it has none.
    pub fn read_resource(&self, uri: &str) -> Result<String> {
        let token = CancellationToken::new();
        let answer = self.call(
            &token,
            "resources/read",
            json!({ "uri": uri }),
            LIST_TIMEOUT,
        )?;
        let parts = answer["contents"].as_array().into_iter().flatten();
        let texts: Vec<&str> = parts.filter_map(|part| part["text"].as_str()).collect();
        Ok(shortened(texts.join("\n")))
    }

    /// The messages of prompt `name` with `arguments`.
    pub fn prompt(&self, name: &str, arguments: &serde_json::Map<String, Value>) -> Result<Value> {
        let token = CancellationToken::new();
        let params = json!({ "name": name, "arguments": arguments });
        self.call(&token, "prompts/get", params, LIST_TIMEOUT)
    }

    /// Whether what the server offers changed since this was asked last.
    pub fn changed(&self) -> bool {
        self.transport.changed()
    }

    pub fn ended(&self) -> bool {
        self.transport.ended()
    }

    /// Every page of what `method` lists under `key`.
    fn every<T: serde::de::DeserializeOwned>(&self, method: &str, key: &str) -> Result<Vec<T>> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(cursor) => json!({ "cursor": cursor }),
                None => json!({}),
            };
            let page = self.call(&CancellationToken::new(), method, params, LIST_TIMEOUT)?;
            let found: Vec<T> = serde_json::from_value(page[key].clone())
                .map_err(|e| Error::new("mcp.answer-invalid").with("reason", e.to_string()))?;
            tools.extend(found);
            match page["nextCursor"].as_str() {
                Some(next) if !next.is_empty() && cursor.as_deref() != Some(next) => {
                    cursor = Some(next.to_string());
                }
                _ => return Ok(tools),
            }
        }
    }

    /// Calls tool `name` with `arguments`, waiting at most `timeout` or until `token` is
    /// cancelled.
    pub fn call_tool(
        &self,
        name: &str,
        arguments: &Value,
        timeout: Duration,
        token: &CancellationToken,
    ) -> Result<ToolResult> {
        let answer = self.call(
            token,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
            timeout,
        )?;
        Ok(ToolResult {
            text: result_text(&answer),
            is_error: answer["isError"].as_bool().unwrap_or(false),
        })
    }
}

/// The text of a tool's answer: its text parts, what else it holds named.
pub fn result_text(answer: &Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    for item in answer["content"].as_array().into_iter().flatten() {
        match item["type"].as_str() {
            Some("text") => parts.push(item["text"].as_str().unwrap_or("").to_string()),
            Some("resource") => {
                let resource = &item["resource"];
                match resource["text"].as_str() {
                    Some(text) => parts.push(text.to_string()),
                    None => parts.push(format!(
                        "[resource {}]",
                        resource["uri"].as_str().unwrap_or("")
                    )),
                }
            }
            Some("resource_link") => {
                parts.push(format!("[resource {}]", item["uri"].as_str().unwrap_or("")))
            }
            Some(other) => parts.push(format!("[{other}]")),
            None => {}
        }
    }
    if parts.is_empty()
        && let Some(structured) = answer.get("structuredContent")
    {
        parts.push(structured.to_string());
    }
    shortened(parts.join("\n"))
}

fn shortened(text: String) -> String {
    match text.char_indices().nth(RESULT_CHARS) {
        Some((at, _)) => format!("{}\n(the rest of the answer is left out)", &text[..at]),
        None => text,
    }
}

type Waiting = Arc<Mutex<HashMap<u64, Sender<Value>>>>;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A server that is a program of this machine, spoken to over its standard input and output.
pub struct StdioServer {
    child: Mutex<Child>,
    input: Arc<Mutex<ChildStdin>>,
    waiting: Waiting,
    changed: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
}

/// How to start a stdio server.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Launch {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub cwd: Option<PathBuf>,
}

fn write_line(input: &Mutex<ChildStdin>, message: &Value) -> Result<()> {
    let mut line = message.to_string();
    line.push('\n');
    let mut input = lock(input);
    input
        .write_all(line.as_bytes())
        .and_then(|()| input.flush())
        .map_err(|e| Error::new("mcp.io").with("reason", e.to_string()))
}

impl StdioServer {
    /// Starts the server `launch` names.
    pub fn start(launch: &Launch) -> Result<Self> {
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
            // No console window for the server.
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().map_err(|e| {
            Error::new("mcp.start-failed")
                .with("command", launch.command.clone())
                .with("reason", e.to_string())
        })?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err(Error::new("mcp.start-failed")
                .with("command", launch.command.clone())
                .with("reason", "no standard input or output"));
        };
        let input = Arc::new(Mutex::new(input));
        let waiting: Waiting = Arc::default();
        let (reader_input, reader_waiting) = (Arc::clone(&input), Arc::clone(&waiting));
        let changed = Arc::new(AtomicBool::new(false));
        let ended = Arc::new(AtomicBool::new(false));
        let (reader_changed, reader_ended) = (Arc::clone(&changed), Arc::clone(&ended));
        std::thread::Builder::new()
            .name("mcp-stdio".into())
            .spawn(move || {
                for line in BufReader::new(output).lines() {
                    let Ok(line) = line else { break };
                    let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
                        continue;
                    };
                    if tells_change(&message) {
                        reader_changed.store(true, Ordering::SeqCst);
                    }
                    receive(message, &reader_input, &reader_waiting);
                }
                // The server is gone: whoever waits hears so.
                reader_ended.store(true, Ordering::SeqCst);
                lock(&reader_waiting).clear();
            })
            .map_err(|e| {
                Error::new("mcp.start-failed")
                    .with("command", launch.command.clone())
                    .with("reason", e.to_string())
            })?;
        Ok(Self {
            child: Mutex::new(child),
            input,
            waiting,
            changed,
            ended,
        })
    }
}

/// Handles `message` from a stdio server: an answer goes to whoever waits for it, a request of
/// the server's is answered.
fn receive(message: Value, input: &Mutex<ChildStdin>, waiting: &Waiting) {
    let id = message.get("id").cloned();
    if let Some(method) = message.get("method").and_then(Value::as_str) {
        let Some(id) = id else { return };
        let answer = if method == "ping" {
            json!({ "jsonrpc": "2.0", "id": id, "result": {} })
        } else {
            json!({ "jsonrpc": "2.0", "id": id,
                    "error": { "code": -32601, "message": "method not found" } })
        };
        let _ = write_line(input, &answer);
        return;
    }
    if let Some(id) = id.as_ref().and_then(Value::as_u64)
        && let Some(reply) = lock(waiting).remove(&id)
    {
        let _ = reply.send(message);
    }
}

impl Transport for StdioServer {
    fn request(
        &self,
        id: u64,
        message: &Value,
        timeout: Duration,
        token: &CancellationToken,
    ) -> Result<Value> {
        let (reply, answer) = mpsc::channel();
        lock(&self.waiting).insert(id, reply);
        if let Err(error) = write_line(&self.input, message) {
            lock(&self.waiting).remove(&id);
            return Err(error);
        }
        let until = std::time::Instant::now() + timeout;
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            match answer.recv_timeout(left.min(Duration::from_millis(200))) {
                Ok(message) => return Ok(message),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if token.is_cancelled() || left.is_zero() {
                        lock(&self.waiting).remove(&id);
                        return Err(if token.is_cancelled() {
                            Error::cancelled()
                        } else {
                            Error::new("mcp.timeout").with("seconds", timeout.as_secs())
                        });
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Error::new("mcp.exited")),
            }
        }
    }

    fn notify(&self, message: &Value) -> Result<()> {
        write_line(&self.input, message)
    }

    fn changed(&self) -> bool {
        self.changed.swap(false, Ordering::SeqCst)
    }

    fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }
}

impl Drop for StdioServer {
    fn drop(&mut self) {
        let mut child = lock(&self.child);
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// An HTTP request, as [`Http`] has it sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Post {
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// What is posted; nothing is asked for with a `GET`.
    pub body: Option<String>,
    pub timeout: Duration,
}

/// What came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

type SendFn = dyn Fn(&Post) -> Result<Answered> + Send + Sync;

/// A server reached over HTTP (the streamable HTTP transport).
pub struct Http {
    url: String,
    headers: Vec<(String, String)>,
    session: Mutex<Option<String>>,
    send: Box<SendFn>,
    changed: AtomicBool,
    /// The server knows its session no longer.
    ended: AtomicBool,
}

impl Http {
    /// A server at `url`, sent `headers` with every request (such as a token); `send` sends.
    pub fn new(
        url: String,
        headers: Vec<(String, String)>,
        send: impl Fn(&Post) -> Result<Answered> + Send + Sync + 'static,
    ) -> Self {
        Self {
            url,
            headers,
            session: Mutex::new(None),
            send: Box::new(send),
            changed: AtomicBool::new(false),
            ended: AtomicBool::new(false),
        }
    }

    fn post(&self, message: &Value, timeout: Duration) -> Result<Answered> {
        let mut headers = self.headers.clone();
        headers.push(("Content-Type".into(), "application/json".into()));
        headers.push((
            "Accept".into(),
            "application/json, text/event-stream".into(),
        ));
        headers.push(("MCP-Protocol-Version".into(), PROTOCOL_VERSION.into()));
        if let Some(session) = lock(&self.session).clone() {
            headers.push(("Mcp-Session-Id".into(), session));
        }
        let answered = (self.send)(&Post {
            url: self.url.clone(),
            headers,
            body: Some(message.to_string()),
            timeout,
        })?;
        if let Some((_, session)) = answered
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("mcp-session-id"))
        {
            *lock(&self.session) = Some(session.clone());
        }
        if answered.status == 404 && lock(&self.session).is_some() {
            self.ended.store(true, Ordering::SeqCst);
        }
        // Told along with an answer, as nothing else is listened to.
        if answered.body.contains("/list_changed") {
            self.changed.store(true, Ordering::SeqCst);
        }
        let named = |(name, _): &(String, String)| name.eq_ignore_ascii_case("authorization");
        if answered.status == 401 && !self.headers.iter().any(named) {
            return Err(Error::new("mcp.sign-in-required"));
        }
        if !(200..300).contains(&answered.status) {
            return Err(Error::new("mcp.http-status")
                .with("status", i64::from(answered.status))
                .with(
                    "reason",
                    answered.body.chars().take(300).collect::<String>(),
                ));
        }
        Ok(answered)
    }
}

/// The answer with `id` in `body`: JSON, or server-sent events whose data holds it.
pub fn answer_in(body: &str, id: u64) -> Option<Value> {
    let is_it = |message: &Value| message.get("id").and_then(Value::as_u64) == Some(id);
    if let Ok(message) = serde_json::from_str::<Value>(body.trim()) {
        return match message {
            Value::Array(batch) => batch.into_iter().find(is_it),
            message => is_it(&message).then_some(message),
        };
    }
    let mut data = String::new();
    let mut found = None;
    for line in body.lines().chain(std::iter::once("")) {
        if let Some(rest) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
        } else if line.is_empty() && !data.is_empty() {
            if let Ok(message) = serde_json::from_str::<Value>(&data)
                && is_it(&message)
            {
                found = Some(message);
            }
            data.clear();
        }
    }
    found
}

impl Transport for Http {
    /// A request sent cannot be taken back: `token` is looked at before it is.
    fn request(
        &self,
        id: u64,
        message: &Value,
        timeout: Duration,
        token: &CancellationToken,
    ) -> Result<Value> {
        token.check()?;
        let answered = self.post(message, timeout)?;
        answer_in(&answered.body, id).ok_or_else(|| {
            Error::new("mcp.answer-invalid").with("reason", "no answer to the request")
        })
    }

    fn notify(&self, message: &Value) -> Result<()> {
        self.post(message, INITIALIZE_TIMEOUT).map(|_| ())
    }

    fn changed(&self) -> bool {
        self.changed.swap(false, Ordering::SeqCst)
    }

    fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
#[path = "mcp_test.rs"]
mod tests;
