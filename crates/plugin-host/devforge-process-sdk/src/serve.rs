//! The plugin side: reads the IDE's messages, hands them to a [`Plugin`] and answers.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::context::{Call, Cx, Handling, Open, current_cancelled};
use crate::framing::{read_frame, write_frame};
use crate::jsonrpc::{RpcError, RpcId, RpcMessage};
use crate::pool::{Blocked, Job, Lanes, Pool};
use crate::ran::Ran;
use crate::serial::{Locked, SerialPlugin};

/// Where a call from the plugin's UI comes from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiCaller {
    /// The window the UI module runs in.
    pub window: String,
    /// The project open in that window.
    #[serde(default)]
    pub project: Option<PathBuf>,
}

/// What a declarative view asks of a data provider: one page of the items below `parent` (the
/// top level if `None`) matching `query`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRequest {
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_limit")]
    pub limit: usize,
}

fn default_limit() -> usize {
    100
}

/// What a process plugin does. Calls may arrive at the same time, each on a thread of its own,
/// so the plugin keeps its state behind locks ([`PluginMutex`](crate::PluginMutex),
/// [`PluginRwLock`](crate::PluginRwLock)) and does not hold one while it asks the IDE; work
/// that must not overlap for the same thing takes turns in a [`Serial`](crate::Serial). Events
/// arrive one at a time, in order, on a thread of their own. Each call gets a [`Cx`]: the way
/// back to the IDE, and whether the IDE still wants the answer. A plugin that would rather take
/// one call at a time implements [`SerialPlugin`](crate::SerialPlugin).
pub trait Plugin: Send + Sync + 'static {
    fn activate(&self, _cx: &Cx) -> Result<()> {
        Ok(())
    }

    fn deactivate(&self, _cx: &Cx) -> Result<()> {
        Ok(())
    }

    /// Runs a command the plugin contributes.
    fn command(&self, _cx: &Cx, id: &str, _args: Value) -> Result<Value> {
        Err(Error::new("plugin.command.unsupported").with("command", id))
    }

    /// An event of the IDE, such as `platform.window.closed` (`{window}`).
    fn event(&self, _cx: &Cx, _topic: &str, _event: Value) {}

    /// A call from one of the plugin's own UI modules.
    fn ui_request(
        &self,
        _cx: &Cx,
        _caller: &UiCaller,
        method: &str,
        _params: Value,
    ) -> Result<Value> {
        Err(Error::new("plugin.ui-request.unsupported").with("method", method))
    }

    /// One page of the data `provider` for the plugin's declarative view in `caller`'s window:
    /// `{items, total}`, tree items saying `hasChildren`.
    fn view_page(
        &self,
        _cx: &Cx,
        _caller: &UiCaller,
        provider: &str,
        _request: PageRequest,
    ) -> Result<Value> {
        Err(Error::new("plugin.view-provider.unsupported").with("provider", provider))
    }

    /// A call to an extension the plugin contributes with `impl = "<implementation>"`, made by
    /// the plugin owning the extension point (see [`Host::call_extension`]).
    fn call_extension(
        &self,
        _cx: &Cx,
        implementation: &str,
        method: &str,
        _args: Value,
    ) -> Result<Value> {
        Err(Error::new("plugin.extension.unsupported")
            .with("implementation", implementation)
            .with("method", method))
    }

    /// A call to a service the plugin declares (`[[services]]` with `impl =
    /// "<implementation>"`), made by a plugin that depends on it (see [`Host::call_service`]).
    /// A service may take long: answer through `reply`, later and from another thread, so
    /// the plugin keeps serving meanwhile; [`Reply::cancelled`] says when the caller gave up.
    fn call_service(&self, _cx: &Cx, call: ServiceCall, reply: Reply) {
        reply.send(Err(Error::new("plugin.service.unsupported")
            .with("implementation", call.implementation)
            .with("method", call.method)));
    }
}

/// The plugin calling one of this plugin's services, as the IDE vouches for it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ServiceCaller {
    pub plugin: String,
    /// Where it is installed.
    pub dir: PathBuf,
}

/// A call to one of the plugin's services.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ServiceCall {
    pub implementation: String,
    pub method: String,
    #[serde(default)]
    pub args: Value,
    pub caller: ServiceCaller,
}

/// The answer to a [`ServiceCall`]: sent once, from any thread. Dropping it unsent answers
/// `plugin.service.unanswered`, or `plugin.panicked` (`method`) when a panic drops it.
#[derive(Debug)]
pub struct Reply {
    host: Host,
    call: Option<Arc<Call>>,
    /// The service's method.
    method: String,
}

impl Reply {
    pub fn send(mut self, outcome: Result<Value>) {
        self.answer(outcome);
    }

    /// Whether the caller gave up on the answer (see [`Cx::cancelled`]).
    pub fn cancelled(&self) -> bool {
        self.call.as_deref().is_some_and(Call::is_cancelled)
    }

    fn answer(&mut self, outcome: Result<Value>) {
        if let Some(call) = self.call.take() {
            self.host.answer(&call, outcome);
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        let error = if std::thread::panicking() {
            Error::new("plugin.panicked").with("method", self.method.as_str())
        } else {
            Error::new("plugin.service.unanswered")
        };
        self.answer(Err(error));
    }
}

/// How long [`Host::request`] waits for the IDE.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

/// The longest a service call may take.
pub const SERVICE_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// One extension contributed to a point, as [`Host::extensions`] lists it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contribution {
    /// The contributing plugin.
    pub plugin: String,
    /// The extension's `id`, when it has one.
    #[serde(default)]
    pub id: Option<String>,
    /// Whether it names code (`impl`) that [`Host::call_extension`] can reach.
    pub callable: bool,
    /// The manifest entry.
    pub data: Value,
}

/// Where the answer to each waiting request goes, by request id; `None` once the IDE is gone.
type Waiting = Option<HashMap<i64, mpsc::Sender<std::result::Result<Value, RpcError>>>>;

/// A response read by [`Host::fetch`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fetched {
    pub status: u16,
    #[serde(default)]
    pub content_type: Option<String>,
    pub text: String,
}

/// How long [`Host::download`] waits for the IDE: big files on slow links take a while.
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(6 * 60 * 60);

/// How long [`Host::http`] waits for the server's answer.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// What [`Host::ai_complete`] fills in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiComplete {
    /// The project the file is in, whose AI settings and ignore rules apply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<std::path::PathBuf>,
    pub path: std::path::PathBuf,
    pub prefix: String,
    pub suffix: String,
    /// The most tokens to write; 256 when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    /// Where the model stops, such as a blank line.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stop: Vec<String>,
    /// Other files' code worth knowing, sent ahead of the prefix (at most 8, 8000 characters
    /// each); a file outside the workspace or kept home by the AI ignore rules is left out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub context: Vec<ContextFile>,
}

/// What [`Host::ai_ask`] asks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiAsk {
    /// The project the file is in, whose AI settings and ignore rules apply.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<std::path::PathBuf>,
    /// The file the question is about, absolute.
    pub path: std::path::PathBuf,
    /// What the model does.
    pub system: String,
    /// The code and the question.
    pub prompt: String,
    /// The most tokens to write; 1024 when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
}

/// A piece of another file for [`AiComplete::context`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ContextFile {
    /// Absolute.
    pub path: std::path::PathBuf,
    pub text: String,
}

/// A request [`Host::http`] sends as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// A body that is not text, in Base64, instead of `body`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_base64: Option<String>,
    /// Whether an answer that leads elsewhere is answered as it is rather than followed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keep_redirects: bool,
    /// The most bytes of the body to read; the IDE's default when none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<u64>,
}

/// What the server answered [`Host::http`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub status: u16,
    #[serde(default)]
    pub reason: String,
    /// In the order received, names lowercase.
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: String,
    /// Whether the body was not UTF-8 (then read with replacement characters).
    #[serde(default)]
    pub binary: bool,
    /// Whether the body went on past the limit.
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub millis: u64,
}

/// What [`Host::stream`] asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Split a `text/event-stream` answer into server-sent events.
    pub sse: bool,
    /// The longest the whole body may take; the IDE's default (10 minutes) when none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// A plugin contributing to one of this plugin's points, whose granted hosts count instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf_of: Option<String>,
}

/// A piece of an answer [`Host::stream`] reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamPart {
    /// First: the status and headers (names lowercase).
    Head {
        status: u16,
        reason: String,
        headers: Vec<(String, String)>,
    },
    /// Text of the body as it arrived (never splitting a character).
    Data(String),
    /// A server-sent event, when the request asked for them and the answer is an event stream.
    Event {
        event: String,
        data: String,
        id: Option<String>,
    },
}

/// How a stream ended.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamEnd {
    pub bytes: u64,
    pub millis: u64,
    /// Whether it stopped because the plugin asked (or its call was cancelled).
    pub cancelled: bool,
}

/// What reaches a call waiting in [`Host::stream`], in order.
enum Streaming {
    Part(Value),
    Done(Result<Value>),
}

/// The event the IDE sends pieces of a stream with.
const STREAMED: &str = "net/streamed";

/// Something third-party a plugin wants to download, as the user is asked about it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Component {
    /// What its makers call it, such as `debugpy`.
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// An SPDX expression.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// What it is for: a text of the plugin, by key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The files it is made of; for [`Host::download`], more than its own when several belong
    /// together and are to be asked about once.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<String>,
    /// How large they are together.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// The setting (`section.name`) that names one of the user's own instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting: Option<String>,
    /// Whether the user waits for it, having started what needs it: they are then asked again
    /// after declining. Not for what the plugin prepares by itself.
    pub wanted: bool,
}

/// What [`Host::download`] asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRequest {
    pub url: String,
    /// Where the file goes, relative to the plugin's data folder.
    pub path: String,
    /// `{algorithm: "sha256" | "sha512", value: hex}`; also lets the IDE use mirrors.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checksum: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// The key of the plugin's task that shows the progress; cancelling it stops the download.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// A plugin contributing to one of this plugin's points, whose granted hosts count instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf_of: Option<String>,
    /// What the user is asked about first; without it, the file by its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<Component>,
    /// The user chose exactly this download just now: they are not asked again.
    pub asked: bool,
}

/// A file [`Host::download`] put in place.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Downloaded {
    /// Its absolute path.
    pub path: String,
    pub size: u64,
    /// Where it really came from.
    pub url: String,
    /// Whether that was a mirror.
    #[serde(default)]
    pub mirror: bool,
}

/// Answers the plugin waits for, by request id, and the IDE's requests it has not answered.
#[derive(Default)]
struct Calls {
    next: AtomicI64,
    waiting: Mutex<Waiting>,
    open: Open,
    /// Calls reading a stream, by its name.
    streams: Mutex<HashMap<String, mpsc::Sender<Streaming>>>,
}

impl Calls {
    fn waiting(&self) -> std::sync::MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Hands an answer to whoever waits for it.
    fn answered(&self, id: i64, outcome: std::result::Result<Value, RpcError>) {
        if let Some(reply) = self.waiting().as_mut().and_then(|map| map.remove(&id)) {
            let _ = reply.send(outcome);
        }
    }

    /// The IDE is gone: nothing more will be answered.
    fn close(&self) {
        *self.waiting() = None;
        self.streams().clear();
    }

    fn streams(&self) -> std::sync::MutexGuard<'_, HashMap<String, mpsc::Sender<Streaming>>> {
        self.streams.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Hands a piece of a stream to the call reading it, in the order they came.
    fn streamed(&self, event: Value) {
        let Some(name) = event.get("stream").and_then(Value::as_str) else {
            return;
        };
        if let Some(reader) = self.streams().get(name) {
            let _ = reader.send(Streaming::Part(event));
        }
    }
}

/// The plugin's way back to the IDE. Cheap to clone and usable from any thread.
#[derive(Clone)]
pub struct Host {
    out: Arc<Mutex<Box<dyn Write + Send>>>,
    calls: Arc<Calls>,
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host").finish_non_exhaustive()
    }
}

impl Host {
    fn send(&self, message: &RpcMessage) -> Result<()> {
        let mut out = self.out.lock().unwrap_or_else(|p| p.into_inner());
        write_frame(&mut *out, &message.encode())
    }

    /// Answers the IDE's request `call`.
    fn answer(&self, call: &Call, outcome: Result<Value>) {
        self.calls.open.end(call);
        let reply = RpcMessage::Response {
            id: Some(call.id().clone()),
            outcome: outcome.map_err(|error| RpcError::from_error(&error)),
        };
        // The IDE went away; reading ends soon.
        let _ = self.send(&reply);
    }

    /// Asks the IDE and waits for its answer, at most [`REQUEST_TIMEOUT`]. Errors: the IDE's,
    /// `process.request.timeout` (`method`, `millis`), or `process.host.gone` when the IDE
    /// stopped talking, [`Error::cancelled`] when the IDE cancelled the call being handled
    /// on this thread.
    ///
    /// In debug builds it panics when the calling thread holds a
    /// [`PluginMutex`](crate::PluginMutex) or [`PluginRwLock`](crate::PluginRwLock).
    ///
    /// The plugin keeps receiving while it waits, and a [`Plugin`] takes the calls that come
    /// meanwhile, those the IDE makes to answer this one too. A [`SerialPlugin`] cannot take
    /// a call that comes back to it before the answer: that call waits until the timeout.
    pub fn request(&self, method: &str, params: Value) -> Result<Value> {
        self.request_within(REQUEST_TIMEOUT, method, params)
    }

    /// [`Self::request`], waiting at most `timeout`.
    pub fn request_within(&self, timeout: Duration, method: &str, params: Value) -> Result<Value> {
        #[cfg(debug_assertions)]
        assert!(
            !crate::sync::holding(),
            "asked the IDE ({method}) while holding a PluginMutex or PluginRwLock: \
             a call needing the lock waits meanwhile, and the IDE may need one to answer"
        );
        if current_cancelled() {
            return Err(Error::cancelled());
        }
        let id = self.calls.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (reply, answer) = mpsc::channel();
        match self.calls.waiting().as_mut() {
            Some(waiting) => waiting.insert(id, reply),
            None => return Err(Error::new("process.host.gone")),
        };
        if let Err(error) = self.send(&RpcMessage::request(id, method, params)) {
            self.calls.waiting().as_mut().map(|map| map.remove(&id));
            return Err(error);
        }
        let waited = {
            let _blocked = Blocked::begin();
            answer.recv_timeout(timeout)
        };
        match waited {
            Ok(outcome) => outcome.map_err(RpcError::into_error),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.calls.waiting().as_mut().map(|map| map.remove(&id));
                Err(Error::new("process.request.timeout")
                    .with("method", method)
                    .with(
                        "millis",
                        u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
                    ))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Error::new("process.host.gone")),
        }
    }

    /// The extensions contributed to `point`, which this plugin declares.
    pub fn extensions(&self, point: &str) -> Result<Vec<Contribution>> {
        let listed = self.request("extensions/list", json!({ "point": point }))?;
        serde_json::from_value(listed)
            .map_err(|e| Error::new("process.rpc.invalid-result").with("reason", e.to_string()))
    }

    /// Calls `method` of the extension `plugin` contributes to `point` (the one with `id`, or
    /// its only callable one), starting that plugin first if needed. Only the plugin that
    /// declares `point` may call its extensions.
    pub fn call_extension(
        &self,
        point: &str,
        plugin: &str,
        id: Option<&str>,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        self.request(
            "extensions/call",
            json!({ "point": point, "plugin": plugin, "id": id, "method": method, "args": args }),
        )
    }

    /// Calls `method` of the service `interface` that a plugin this plugin depends on declares,
    /// waiting at most `timeout` (the IDE allows at most [`SERVICE_TIMEOUT`]). Errors: the
    /// service's, `services.not-found` (`interface`) when no dependency offers it.
    pub fn call_service(
        &self,
        interface: &str,
        method: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<Value> {
        let timeout = timeout.min(SERVICE_TIMEOUT);
        let millis = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
        self.request_within(
            timeout + Duration::from_secs(5),
            "services/call",
            json!({ "interface": interface, "method": method, "args": args, "timeoutMs": millis }),
        )
    }

    /// Reads `url` from the network as the user set it up (proxy, certificates), at most
    /// `max_bytes` (the IDE's default when `None`). The host must be granted in the plugin's
    /// `[permissions] network`; errors are the IDE's (`net.denied`, `download.*`…).
    pub fn fetch(&self, url: &str, max_bytes: Option<u64>) -> Result<Fetched> {
        self.fetch_on_behalf(url, max_bytes, None)
    }

    /// [`Host::fetch`] with the hosts granted to `on_behalf_of`, a plugin contributing to one of
    /// this plugin's extension points.
    pub fn fetch_on_behalf(
        &self,
        url: &str,
        max_bytes: Option<u64>,
        on_behalf_of: Option<&str>,
    ) -> Result<Fetched> {
        let mut params = json!({ "url": url, "maxBytes": max_bytes });
        if let Some(plugin) = on_behalf_of {
            params["onBehalfOf"] = json!(plugin);
        }
        let read = self.request("net/fetch", params)?;
        serde_json::from_value(read)
            .map_err(|e| Error::new("process.rpc.invalid-result").with("reason", e.to_string()))
    }

    /// The plugin's secret `name` (such as a token) from the operating system's credential
    /// store; `None` when it has none. Needs the permission `secrets = ["own"]`. Errors:
    /// `secrets.not-permitted`, `secrets.key.invalid`, `secrets.store.unavailable`.
    pub fn secret(&self, name: &str) -> Result<Option<String>> {
        let answer = self.request("secrets/get", json!({ "name": name }))?;
        Ok(answer["value"].as_str().map(str::to_string))
    }

    /// Keeps `value` as the plugin's secret `name`.
    pub fn set_secret(&self, name: &str, value: &str) -> Result<()> {
        self.request("secrets/set", json!({ "name": name, "value": value }))
            .map(|_| ())
    }

    /// Forgets the plugin's secret `name`; forgetting one it does not have is not an error.
    pub fn delete_secret(&self, name: &str) -> Result<()> {
        self.request("secrets/delete", json!({ "name": name }))
            .map(|_| ())
    }

    /// Fills in the text between `prefix` and `suffix` of the file at `path` (of `workspace`)
    /// with the user's completion model, as their AI settings allow, waiting at most
    /// `timeout`. `None` when there is nothing to suggest: AI is off, no completion model is
    /// set, or the file is one the AI ignore rules keep home. Needs the permission
    /// `ai = ["complete"]`. Errors: `ai.not-permitted`, and the model's (`ai.*`).
    pub fn ai_complete(&self, request: &AiComplete, timeout: Duration) -> Result<Option<String>> {
        let params = serde_json::to_value(request)
            .map_err(|e| Error::new("process.rpc.invalid-params").with("reason", e.to_string()))?;
        let answer = self.request_within(timeout, "ai/complete", params)?;
        Ok(answer["text"].as_str().map(str::to_string))
    }

    /// The text of the file at `path` as the editor holds it, unsaved changes included; `None`
    /// when the file is not open in an editor.
    pub fn editor_text(&self, path: &std::path::Path) -> Result<Option<String>> {
        let answer = self.request("editor/text", json!({ "path": path }))?;
        Ok(answer["text"].as_str().map(str::to_string))
    }

    /// Asks the user's edit model (their chat model when none is set) about the file at
    /// `request.path`, as their AI settings allow, waiting at most `timeout`; the answer without
    /// Markdown fences. `None` when AI is off, no model is set, or the file is one the AI ignore
    /// rules keep home. Needs the permission `ai = ["ask"]`. Errors: `ai.not-permitted`,
    /// `ai.refused`, `ai.edit-too-long`, `ai.edit-redacted`, and the provider's.
    pub fn ai_ask(&self, request: &AiAsk, timeout: Duration) -> Result<Option<String>> {
        let params = serde_json::to_value(request)
            .map_err(|e| Error::new("process.rpc.invalid-params").with("reason", e.to_string()))?;
        let answer = self.request_within(timeout, "ai/ask", params)?;
        Ok(answer["text"].as_str().map(str::to_string))
    }

    /// [`Host::ai_ask`] with the text of other files in the prompt too (a review's): `files`
    /// (absolute, inside the workspace) are checked against the AI ignore rules like the
    /// question's own file and named in the request log; `None` when one may not be sent.
    pub fn ai_ask_with_files(
        &self,
        request: &AiAsk,
        files: &[std::path::PathBuf],
        timeout: Duration,
    ) -> Result<Option<String>> {
        let mut params = serde_json::to_value(request)
            .map_err(|e| Error::new("process.rpc.invalid-params").with("reason", e.to_string()))?;
        params["files"] = json!(files);
        let answer = self.request_within(timeout, "ai/ask", params)?;
        Ok(answer["text"].as_str().map(str::to_string))
    }

    /// The IDE agent's read-only tools a plugin may offer agents outside the IDE, for the
    /// project at `workspace`: `{name, description, inputSchema}` each. Needs the permission
    /// `ai = ["tools"]`. Errors: `ai.not-permitted`, `ai.disabled` where AI is off.
    pub fn ai_tools(&self, workspace: &std::path::Path) -> Result<Vec<Value>> {
        let answer = self.request("ai/tools", json!({ "workspace": workspace }))?;
        Ok(answer["tools"].as_array().cloned().unwrap_or_default())
    }

    /// Runs the read-only IDE tool `name` on `input` in the project at `workspace`, waiting at
    /// most `timeout`: the text for the agent, and the files (relative) whose content it
    /// carries. Needs the permission `ai = ["tools"]`. Errors: `ai.not-permitted`,
    /// `ai.disabled`, `ai.tool-unknown`, `ai.tool-approval-required`, and the tool's own.
    pub fn ai_call_tool(
        &self,
        workspace: &std::path::Path,
        name: &str,
        input: &Value,
        timeout: Duration,
    ) -> Result<(String, Vec<String>)> {
        let answer = self.request_within(
            timeout,
            "ai/callTool",
            json!({ "workspace": workspace, "name": name, "input": input }),
        )?;
        let files = answer["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f.as_str().map(str::to_string))
            .collect();
        Ok((answer["text"].as_str().unwrap_or("").to_string(), files))
    }

    /// Which of `paths` (relative to the project at `workspace`, `/` between folders) the AI
    /// ignore rules keep from the AI: what a plugin must not hand it.
    pub fn ai_ignored(
        &self,
        workspace: &std::path::Path,
        paths: &[String],
    ) -> Result<std::collections::HashSet<String>> {
        let answer = self.request(
            "ai/ignored",
            json!({ "workspace": workspace, "paths": paths }),
        )?;
        Ok(answer["ignored"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p.as_str().map(str::to_string))
            .collect())
    }

    /// The `limit` parts of the project closest in meaning to `query`, by the embedding model
    /// the user named: `{hits: [{path, first, last, score, code}], missing, files}`, where
    /// `missing` of `files` are not searched yet (asking again goes on with them). `None` when
    /// the user named no such model. What the AI ignore rules keep home is never among them.
    pub fn ai_search_meaning(
        &self,
        workspace: &std::path::Path,
        query: &str,
        limit: usize,
    ) -> Result<Option<Value>> {
        let answer = self.request(
            "ai/searchMeaning",
            json!({ "workspace": workspace, "query": query, "limit": limit }),
        )?;
        Ok(Some(answer).filter(|answer| !answer.is_null()))
    }

    /// Sets the organization's AI policy, a layer the user cannot widen (`enabled`,
    /// `providers`, `hosts`, `web`, `terminal`, `agentMode`, `roles`); `None` removes it. Needs
    /// `ai = ["organization"]`. Plugins with `ai = ["audit"]` get each finished request's audit
    /// record as the event `ai.audited`.
    pub fn ai_set_organization(&self, policy: Option<&Value>) -> Result<()> {
        self.request("ai/organization", json!({ "policy": policy }))?;
        Ok(())
    }

    /// Starts an agent session on `text` in `workspace`, a folder inside the plugin's data
    /// folder (a worktree it made), in `mode` (`auto` when `None`); returns the session's id.
    /// A call that needs approval waits for the user, who finds the session in the agent's window.
    /// Needs `ai = ["agent"]`; the plugin hears `ai.agentFinished` `{session, workspace,
    /// finish, error}` when one of its sessions ends.
    pub fn ai_agent_start(
        &self,
        workspace: &std::path::Path,
        text: &str,
        mode: Option<&str>,
    ) -> Result<i64> {
        let answer = self.request(
            "ai/agentStart",
            json!({ "workspace": workspace, "text": text, "mode": mode }),
        )?;
        answer["session"]
            .as_i64()
            .ok_or_else(|| Error::new("ai.session-unknown"))
    }

    /// As [`Host::ai_agent_start`], with the `options` an `aiBackground` was asked to start with:
    /// the mode, the model and what goes along.
    pub fn ai_agent_start_with(
        &self,
        workspace: &std::path::Path,
        text: &str,
        options: &Value,
    ) -> Result<i64> {
        let answer = self.request(
            "ai/agentStart",
            json!({ "workspace": workspace, "text": text, "options": options }),
        )?;
        answer["session"]
            .as_i64()
            .ok_or_else(|| Error::new("ai.session-unknown"))
    }

    /// Where a session the plugin started stands: `{session, workspace, running, finish}`.
    pub fn ai_agent_status(&self, session: i64) -> Result<Value> {
        self.request("ai/agentStatus", json!({ "session": session }))
    }

    /// Stops a session the plugin started.
    pub fn ai_agent_stop(&self, session: i64) -> Result<()> {
        self.request("ai/agentStop", json!({ "session": session }))?;
        Ok(())
    }

    /// The programs run configurations of `project` started that run now, newest first:
    /// `[{name, type, started, addresses}]`, `addresses` where each said it can be reached.
    pub fn running(&self, project: &std::path::Path) -> Result<Vec<Value>> {
        let answer = self.request("run/running", json!({ "project": project }))?;
        Ok(answer["running"].as_array().cloned().unwrap_or_default())
    }

    /// The files named one of `names` (ignoring ASCII case) in the project `window` shows,
    /// absolute: its own files only, not those of its dependencies or build output.
    pub fn project_files(&self, window: &str, names: &[&str]) -> Result<Vec<std::path::PathBuf>> {
        let answer = self.request("project/files", json!({ "window": window, "names": names }))?;
        serde_json::from_value(answer["paths"].clone())
            .map_err(|e| Error::new("process.rpc.invalid-result").with("reason", e.to_string()))
    }

    /// Which of `folders` in the project at `project` are not its own: dependencies, caches and
    /// build output, which search and the indexes leave out.
    pub fn left_out(
        &self,
        project: &std::path::Path,
        folders: &[std::path::PathBuf],
    ) -> Result<Vec<std::path::PathBuf>> {
        let asked = json!({ "project": project, "paths": folders });
        let answer = self.request("project/leftOut", asked)?;
        serde_json::from_value(answer["paths"].clone())
            .map_err(|e| Error::new("process.rpc.invalid-result").with("reason", e.to_string()))
    }

    /// What the libraries of the project at `project` hold, as items of a tree: below the item
    /// `parent`, or for none the item that holds them all, if the project has any. Packages that
    /// only hold another share an item with it if `compact`.
    pub fn libraries(
        &self,
        project: &std::path::Path,
        parent: Option<&str>,
        compact: bool,
    ) -> Result<Vec<Value>> {
        let asked = json!({ "project": project, "parent": parent, "compact": compact });
        let answer = self.request("project/libraries", asked)?;
        Ok(answer["items"].as_array().cloned().unwrap_or_default())
    }

    /// Says that what the plugin finds as libraries of `project` (of every one for none) is
    /// another now, such as after the user chose another SDK.
    pub fn libraries_changed(&self, project: Option<&str>) {
        let _ = self.request("project/librariesChanged", json!({ "project": project }));
    }

    /// The lines of the file at `path` (its text `text`) that some plugin's run configurations
    /// can run: `[{line, name, type, …}]`, lines counted from 0.
    pub fn run_places(
        &self,
        window: &str,
        path: &std::path::Path,
        text: &str,
    ) -> Result<Vec<Value>> {
        let place = json!({ "window": window, "path": path, "text": text });
        let answer = self.request("run/places", place)?;
        Ok(answer.as_array().cloned().unwrap_or_default())
    }

    /// Runs what is at `line` of the file at `path` in `window`, as a click beside the line does.
    pub fn run_here(
        &self,
        window: &str,
        path: &std::path::Path,
        text: &str,
        line: usize,
    ) -> Result<Value> {
        let place = json!({ "window": window, "path": path, "text": text, "line": line });
        self.request("run/here", place)
    }

    /// The files open in editors, absolute.
    pub fn open_documents(&self) -> Result<Vec<std::path::PathBuf>> {
        let answer = self.request("editor/documents", json!({}))?;
        Ok(answer["paths"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|path| path.as_str().map(std::path::PathBuf::from))
            .collect())
    }

    /// Sends `request` as the user set the network up and answers whatever the server says,
    /// error statuses included, waiting at most [`SEND_TIMEOUT`]. The host must be granted as
    /// for [`Host::fetch`] (an HTTP client asks for every host, `*`). Errors: `net.denied`,
    /// `net.url-invalid`, `net.limit-invalid`, `download.request-invalid`, `download.network`.
    pub fn http(&self, request: &SendRequest) -> Result<Sent> {
        let params = serde_json::to_value(request)
            .map_err(|e| Error::new("process.rpc.invalid-params").with("reason", e.to_string()))?;
        let sent = self.request_within(SEND_TIMEOUT, "net/request", params)?;
        serde_json::from_value(sent)
            .map_err(|e| Error::new("process.rpc.invalid-result").with("reason", e.to_string()))
    }

    /// Sends `request` as the user set the network up and hands `each` the answer while it
    /// arrives: its [`StreamPart::Head`] first, then text or server-sent events. `each`
    /// returns `false` to stop reading (as does cancelling the call this runs in); the pieces
    /// already on their way are dropped. The host must be granted as for [`Host::fetch`].
    /// Errors: `net.denied`, `net.url-invalid`, `net.limit-invalid`, `download.network`,
    /// `process.host.gone`.
    pub fn stream(
        &self,
        request: &StreamRequest,
        mut each: impl FnMut(StreamPart) -> bool,
    ) -> Result<StreamEnd> {
        if current_cancelled() {
            return Err(Error::cancelled());
        }
        let mut params = serde_json::to_value(request)
            .map_err(|e| Error::new("process.rpc.invalid-params").with("reason", e.to_string()))?;
        let id = self.calls.next.fetch_add(1, Ordering::Relaxed) + 1;
        let name = format!("stream-{id}");
        params["stream"] = Value::String(name.clone());
        let (parts, received) = mpsc::channel();
        self.calls.streams().insert(name.clone(), parts.clone());
        let (reply, answer) = mpsc::channel();
        match self.calls.waiting().as_mut() {
            Some(waiting) => waiting.insert(id, reply),
            None => {
                self.calls.streams().remove(&name);
                return Err(Error::new("process.host.gone"));
            }
        };
        // The answer comes after every piece: it joins them so the call sees one ordered line.
        std::thread::spawn(move || {
            let done = match answer.recv() {
                Ok(outcome) => outcome.map_err(RpcError::into_error),
                Err(_) => Err(Error::new("process.host.gone")),
            };
            let _ = parts.send(Streaming::Done(done));
        });
        if let Err(error) = self.send(&RpcMessage::request(id, "net/stream", params)) {
            self.calls.waiting().as_mut().map(|map| map.remove(&id));
            self.calls.streams().remove(&name);
            return Err(error);
        }
        let mut stopped = false;
        let outcome = loop {
            let next = {
                let _blocked = Blocked::begin();
                received.recv()
            };
            let event = match next {
                Ok(Streaming::Part(event)) => event,
                Ok(Streaming::Done(done)) => break done,
                Err(_) => break Err(Error::new("process.host.gone")),
            };
            if stopped {
                continue;
            }
            let keep = match part_of(&event) {
                Some(part) => each(part) && !current_cancelled(),
                None => !current_cancelled(),
            };
            if !keep {
                stopped = true;
                let _ = self.notify("net/cancel", json!({ "stream": name }));
            }
        };
        self.calls.streams().remove(&name);
        serde_json::from_value(outcome?)
            .map_err(|e| Error::new("process.rpc.invalid-result").with("reason", e.to_string()))
    }

    /// Asks the user which of `components` may be downloaded, all in one question. What was
    /// answered already is not asked again, but for a `wanted` one that was declined.
    pub fn allow(&self, components: &[Component]) -> Result<Vec<bool>> {
        let params = json!({ "components": components });
        let answer = self.request_within(DOWNLOAD_TIMEOUT, "net/allow", params)?;
        serde_json::from_value(answer["allowed"].clone())
            .map_err(|e| Error::new("process.rpc.invalid-result").with("reason", e.to_string()))
    }

    /// Downloads a file into the plugin's data folder, as the user set the network up, waiting
    /// at most [`DOWNLOAD_TIMEOUT`]. The host must be granted as for [`Host::fetch`]; errors are
    /// the IDE's (`net.path-outside`, `task.cancelled`, `download.*`…). The user is asked first:
    /// `download.declined` when they do not want it.
    pub fn download(&self, request: &DownloadRequest) -> Result<Downloaded> {
        let params = serde_json::to_value(request)
            .map_err(|e| Error::new("process.rpc.invalid-params").with("reason", e.to_string()))?;
        let done = self.request_within(DOWNLOAD_TIMEOUT, "net/download", params)?;
        serde_json::from_value(done)
            .map_err(|e| Error::new("process.rpc.invalid-result").with("reason", e.to_string()))
    }

    /// The values of the plugin's own settings `keys` (`section.name`, as declared in its
    /// manifest's `[settings]`), or of all of them when `keys` is empty: `{key: value}`. Errors:
    /// `settings.not-owner` (`key`) for a setting the plugin did not declare.
    pub fn settings(&self, keys: &[&str]) -> Result<serde_json::Map<String, Value>> {
        let params = if keys.is_empty() {
            json!({})
        } else {
            json!({ "keys": keys })
        };
        match self.request("settings/get", params)? {
            Value::Object(values) => Ok(values),
            other => Err(Error::new("process.rpc.invalid-result")
                .with("reason", format!("settings are not an object: {other}"))),
        }
    }

    /// The value of the plugin's own setting `key`; `None` when it has none.
    pub fn setting(&self, key: &str) -> Result<Option<Value>> {
        Ok(self.settings(&[key])?.remove(key))
    }

    /// Stores the user's value of the plugin's own setting `key` (`Value::Null` returns it to
    /// its default), as if set in the settings dialog. Errors: `settings.not-owner` (`key`),
    /// `settings.rejected` for a value its schema refuses, `settings.locked`.
    pub fn set_setting(&self, key: &str, value: Value) -> Result<()> {
        self.request("settings/set", json!({ "key": key, "value": value }))
            .map(|_| ())
    }

    /// Sends a notification to the IDE.
    pub fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.send(&RpcMessage::notification(method, params))
    }

    /// Makes the plugin's declarative views that show `provider` load again.
    pub fn view_changed(&self, provider: &str) -> Result<()> {
        self.notify("view/changed", json!({ "provider": provider }))
    }

    /// Tells the IDE that this plugin's language structure answers are out of date though no
    /// text changed (it has loaded something they depend on, such as a schema): the editors
    /// showing its structure ask for it again.
    pub fn structure_changed(&self) -> Result<()> {
        self.notify("structure/refresh", json!({}))
    }

    /// Says that what the plugin's file checkers find may be different now, though the files are
    /// not (the project's classes changed, say): the open files they look at are checked again.
    pub fn check_files(&self) -> Result<()> {
        self.notify("files/check", json!({}))
    }

    /// Tells `plugin`, which depends on this plugin, `data` about a call it made to one of this
    /// plugin's services (see [`ServiceCall::caller`]); it gets the event [`SERVICE_NOTE`]
    /// (`{from, data}`). The IDE drops notes to plugins that do not depend on this one.
    pub fn note_caller(&self, plugin: &str, data: Value) -> Result<()> {
        self.notify("services/note", json!({ "plugin": plugin, "data": data }))
    }

    /// Hands `data` under `topic` to the plugin's UI modules in `window`, or in every window.
    pub fn emit(&self, window: Option<&str>, topic: &str, data: Value) -> Result<()> {
        self.notify(
            "ui/emit",
            json!({ "window": window, "topic": topic, "data": data }),
        )
    }

    /// Shows a notice at the top of `window`'s editor area, or replaces the plugin's notice
    /// with the same `notice["id"]`. `notice` is
    /// `{id, tone?: info|warning|danger, message, params?, actions?: [{id, label, primary?,
    /// settings?}]}`
    /// with `message` and `label` keys in the plugin's messages; at most three actions. An
    /// action with `settings` (a settings page id) opens that page and tells nobody. The
    /// plugin hears of a button with [`NOTICE_ACTION`] and of closing with
    /// [`NOTICE_DISMISSED`].
    pub fn notice(&self, window: &str, mut notice: Value) -> Result<()> {
        if let Some(fields) = notice.as_object_mut() {
            fields.insert("window".into(), json!(window));
        }
        self.notify("ui/notice", notice)
    }

    /// Takes the plugin's notice `id` away from `window`.
    pub fn clear_notice(&self, window: &str, id: &str) -> Result<()> {
        self.notify("ui/clearNotice", json!({ "window": window, "id": id }))
    }

    /// [`Host::notice`] in every window, those opened later too, for what concerns no window
    /// in particular. A button or the close button in any window takes it away from all; the
    /// events name the window it was pressed in.
    pub fn notice_everywhere(&self, mut notice: Value) -> Result<()> {
        if let Some(fields) = notice.as_object_mut() {
            fields.remove("window");
        }
        self.notify("ui/notice", notice)
    }

    /// [`Host::notice`] in the windows of the project that `project`, or a folder or file in it,
    /// belongs to; in all when no window shows it.
    pub fn notice_project(&self, project: &std::path::Path, mut notice: Value) -> Result<()> {
        if let Some(fields) = notice.as_object_mut() {
            fields.remove("window");
            fields.insert("project".into(), json!(project));
        }
        self.notify("ui/notice", notice)
    }

    /// Takes the plugin's notice `id` of [`Host::notice_project`] away.
    pub fn clear_notice_project(&self, project: &std::path::Path, id: &str) -> Result<()> {
        self.notify("ui/clearNotice", json!({ "project": project, "id": id }))
    }

    /// Shows what a service of another plugin tells of a call ([`SERVICE_NOTE`], as the JVM
    /// Bridge plugin's sidecar does) in this plugin's task of the same key; whether it was such
    /// a note. `$/log` (`{level?, text}`) and `$/say` (`{text, params?}`, a text of the other
    /// plugin) are lines of its log, `$/progress` (`{text}` or `{done, total}`) tells how far
    /// it got.
    pub fn task_note(&self, event: &Value) -> bool {
        let note = &event["data"];
        let (Some(key), Some(method)) = (note["key"].as_str(), note["method"].as_str()) else {
            return false;
        };
        let data = &note["data"];
        let line = |level: &str, text: &str| {
            let text = text.trim_end();
            if text.trim().is_empty() {
                return Ok(());
            }
            self.notify(
                "task/log",
                json!({ "key": key, "level": level, "text": text }),
            )
        };
        let told = match method {
            "$/log" => {
                let level = data["level"]
                    .as_str()
                    .filter(|level| ["debug", "info", "warn", "error"].contains(level));
                line(level.unwrap_or("info"), data["text"].as_str().unwrap_or(""))
            }
            "$/say" => self.notify(
                "task/log",
                json!({ "key": key, "message": true, "plugin": event["from"],
                        "text": data["text"], "params": data["params"] }),
            ),
            "$/progress" => match (data["done"].as_f64(), data["total"].as_f64()) {
                (Some(done), Some(total)) if total > 0.0 => self.notify(
                    "task/progress",
                    json!({ "key": key, "fraction": done / total }),
                ),
                _ => line("info", data["text"].as_str().unwrap_or("")),
            },
            _ => return false,
        };
        if let Err(error) = told {
            eprintln!("the task {key} was not told of its work: {error}");
        }
        true
    }

    /// Takes the plugin's notice `id` shown in every window away.
    pub fn clear_notice_everywhere(&self, id: &str) -> Result<()> {
        self.notify("ui/clearNotice", json!({ "id": id }))
    }
}

/// The event a plugin gets (`{window, id, action}`) when the user presses a button of one of
/// its notices; the notice is gone by then.
pub const NOTICE_ACTION: &str = "platform.notice.action";

/// The event a plugin gets (`{window, id}`) when the user closes one of its notices.
pub const NOTICE_DISMISSED: &str = "platform.notice.dismissed";

/// The event a plugin gets (`{keys}`) when some of its own settings change: in the settings
/// dialog, in another window, or by [`Host::set_setting`].
pub const SETTINGS_CHANGED: &str = "platform.settings.changed";

/// The event a plugin gets (`{from, data}`) when a plugin whose service it called tells it about
/// the call (see [`Host::note_caller`]), such as the lines of a long call's log.
pub const SERVICE_NOTE: &str = "platform.service.note";

/// The event a plugin gets (`{key}`) when the user cancels one of its tasks; the task has
/// ended as cancelled by then, so the plugin only stops the work.
pub const TASK_CANCELLED: &str = "platform.task.cancelled";

/// The event a plugin gets (`{key}`) when the user starts again one of its retryable tasks
/// that failed (see [`Host::start_retryable_task`]): the plugin does the work again, under the
/// same key.
pub const TASK_RETRY: &str = "platform.task.retry";

/// The event a plugin gets (`{window, project}`) when a window shows a project: on opening,
/// and again when the window's page reloads.
pub const PROJECT_OPENED: &str = "platform.project.opened";

/// One of the plugin's background tasks, shown in the IDE's tasks panel until it ends. Ending
/// it is [`Task::succeed`] or [`Task::fail`]; dropping it unended fails it with
/// `task.abandoned`.
#[derive(Debug)]
pub struct Task {
    host: Host,
    key: String,
    ended: bool,
}

impl Host {
    /// Starts the task `key` (unique among the plugin's running tasks), titled with the
    /// plugin's text `title` and its `params`.
    pub fn start_task(
        &self,
        key: &str,
        title: &str,
        params: Value,
        cancellable: bool,
    ) -> Result<Task> {
        self.start(key, title, params, cancellable, false)
    }

    /// [`Self::start_task`] for work on the project at `project`: only its windows list it.
    pub fn start_project_task(
        &self,
        project: &std::path::Path,
        key: &str,
        title: &str,
        params: Value,
        cancellable: bool,
    ) -> Result<Task> {
        self.begin(
            key,
            json!({ "key": key, "title": title, "params": params,
                    "cancellable": cancellable, "project": project }),
        )
    }

    /// [`Self::start_task`] for work the user may start again from the tasks panel when it
    /// fails: the plugin then gets [`TASK_RETRY`] with the key.
    pub fn start_retryable_task(
        &self,
        key: &str,
        title: &str,
        params: Value,
        cancellable: bool,
    ) -> Result<Task> {
        self.start(key, title, params, cancellable, true)
    }

    fn start(
        &self,
        key: &str,
        title: &str,
        params: Value,
        cancellable: bool,
        retryable: bool,
    ) -> Result<Task> {
        self.begin(
            key,
            json!({ "key": key, "title": title, "params": params,
                    "cancellable": cancellable, "retryable": retryable }),
        )
    }

    fn begin(&self, key: &str, params: Value) -> Result<Task> {
        self.notify("task/start", params)?;
        Ok(Task {
            host: self.clone(),
            key: key.to_string(),
            ended: false,
        })
    }
}

impl Task {
    pub fn key(&self) -> &str {
        &self.key
    }

    /// How far it got (0–1, `None` while unknown) and the step it is at (a text key).
    pub fn progress(&self, fraction: Option<f32>, step: Option<&str>) -> Result<()> {
        self.host.notify(
            "task/progress",
            json!({ "key": self.key, "fraction": fraction, "step": step }),
        )
    }

    /// A line of its log; `level` is `debug`, `info`, `warn` or `error`.
    pub fn log(&self, level: &str, text: &str) -> Result<()> {
        self.host.notify(
            "task/log",
            json!({ "key": self.key, "level": level, "text": text }),
        )
    }

    /// A line of its log in the user's language: the plugin's text `text` with `params`.
    pub fn say(&self, text: &str, params: Value) -> Result<()> {
        self.host.notify(
            "task/log",
            json!({ "key": self.key, "message": true, "text": text, "params": params }),
        )
    }

    /// Runs `command` as the task's work, with what it prints in the log as it comes. `started`
    /// gets the running program, which ends early when it is killed.
    pub fn run(
        &self,
        command: &mut std::process::Command,
        started: impl FnOnce(Arc<Mutex<std::process::Child>>),
    ) -> std::io::Result<Ran> {
        crate::ran::run(command, started, &|text| {
            let _ = self.log("info", text);
        })
    }

    pub fn succeed(mut self) -> Result<()> {
        self.end(None)
    }

    /// Ends it failed with `error` (its code and parameters, which the IDE translates).
    pub fn fail(mut self, error: &Error) -> Result<()> {
        self.end(Some(error))
    }

    fn end(&mut self, error: Option<&Error>) -> Result<()> {
        self.ended = true;
        self.host
            .notify("task/end", json!({ "key": self.key, "error": error }))
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        if !self.ended {
            let _ = self.end(Some(&Error::new("task.abandoned")));
        }
    }
}

#[derive(Deserialize)]
struct CommandParams {
    id: String,
    #[serde(default)]
    args: Value,
}

#[derive(Deserialize)]
struct EventParams {
    topic: String,
    #[serde(default)]
    event: Value,
}

#[derive(Deserialize)]
struct ViewParams {
    caller: UiCaller,
    provider: String,
    request: PageRequest,
}

#[derive(Deserialize)]
struct ExtensionParams {
    implementation: String,
    method: String,
    #[serde(default)]
    args: Value,
}

#[derive(Deserialize)]
struct UiParams {
    caller: UiCaller,
    method: String,
    #[serde(default)]
    params: Value,
}

fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T> {
    serde_json::from_value(params)
        .map_err(|e| Error::new("process.rpc.invalid-params").with("reason", e.to_string()))
}

fn not_found(method: &str) -> RpcError {
    RpcError {
        code: RpcError::METHOD_NOT_FOUND,
        message: format!("method not found: {method}"),
        data: None,
    }
}

/// What a request is answered with.
fn answer(
    plugin: &dyn Plugin,
    cx: &Cx,
    method: &str,
    params: Value,
) -> std::result::Result<Value, RpcError> {
    let outcome = match method {
        "initialize" => Ok(json!({})),
        "shutdown" | "plugin/importState" => Ok(Value::Null),
        "plugin/exportState" => Ok(Value::Null),
        "plugin/activate" => plugin.activate(cx).map(|()| Value::Null),
        "plugin/deactivate" => plugin.deactivate(cx).map(|()| Value::Null),
        "plugin/handleCommand" => {
            parse::<CommandParams>(params).and_then(|p| plugin.command(cx, &p.id, p.args))
        }
        "plugin/uiRequest" => parse::<UiParams>(params)
            .and_then(|p| plugin.ui_request(cx, &p.caller, &p.method, p.params)),
        "plugin/viewPage" => parse::<ViewParams>(params)
            .and_then(|p| plugin.view_page(cx, &p.caller, &p.provider, p.request)),
        "plugin/callExtension" => parse::<ExtensionParams>(params)
            .and_then(|p| plugin.call_extension(cx, &p.implementation, &p.method, p.args)),
        _ => return Err(not_found(method)),
    };
    outcome.map_err(|error| RpcError::from_error(&error))
}

/// Runs `work` for `method`; a panic in it becomes `plugin.panicked` (`method`, `message`),
/// written to stderr too, which the IDE keeps in the plugin's log.
pub(crate) fn isolated<T>(method: &str, work: impl FnOnce() -> T) -> Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).map_err(|payload| {
        let message = payload
            .downcast_ref::<&str>()
            .map(|text| (*text).to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        eprintln!("devforge-process-sdk: {method} panicked: {message}");
        Error::new("plugin.panicked")
            .with("method", method)
            .with("message", message)
    })
}

/// Handles one request of the IDE and answers it, unless the IDE cancelled it while it waited.
pub(crate) fn handle(
    plugin: &dyn Plugin,
    host: &Host,
    call: Arc<Call>,
    method: &str,
    params: Value,
) {
    if call.is_cancelled() {
        host.answer(&call, Err(Error::cancelled()));
        return;
    }
    let _handling = Handling::start(Some(&call));
    let cx = Cx::new(host.clone(), Some(Arc::clone(&call)));
    if method == "plugin/callService" {
        match parse::<ServiceCall>(params) {
            Ok(service) => {
                let name = service.method.clone();
                let reply = Reply {
                    host: host.clone(),
                    call: Some(call),
                    method: name.clone(),
                };
                // A panic drops the reply, which then answers it.
                let _ = isolated(&name, || {
                    plugin.call_service(&cx, service, reply);
                });
            }
            Err(error) => host.answer(&call, Err(error)),
        }
        return;
    }
    let outcome = isolated(method, || answer(plugin, &cx, method, params))
        .unwrap_or_else(|error| Err(RpcError::from_error(&error)));
    host.calls.open.end(&call);
    let reply = RpcMessage::Response {
        id: Some(call.id().clone()),
        outcome,
    };
    // The IDE went away; reading ends soon.
    let _ = host.send(&reply);
}

#[derive(Deserialize)]
struct CancelParams {
    id: RpcId,
}

/// Serves `plugin` on stdin and stdout until the IDE says `exit` or closes stdin, taking
/// several calls at a time (see [`serve_on`]).
pub fn serve(plugin: impl Plugin) -> Result<()> {
    serve_on(BufReader::new(std::io::stdin()), std::io::stdout(), plugin)
}

/// Serves `plugin` on `input` and `output`. Messages are read on the calling thread; requests
/// run on a pool of threads, at most as many as the machine has cores (4 to 16, or
/// `DEVFORGE_PLUGIN_THREADS`) plus those waiting for the IDE; events run in order on a thread of
/// their own. `initialize`, `plugin/activate`, `plugin/deactivate` and `shutdown` run alone.
///
/// `$/cancelRequest` (`{id}`) marks that request cancelled: it is answered
/// [`Error::cancelled`] without being handled when it had not started yet, and its [`Cx`] says
/// so when it had. A panic fails only its own call, with `plugin.panicked`.
pub fn serve_on(
    input: impl BufRead,
    output: impl Write + Send + 'static,
    plugin: impl Plugin,
) -> Result<()> {
    serve_lanes(input, output, Arc::new(plugin), Lanes::concurrent())
}

/// Serves `plugin` on stdin and stdout until the IDE says `exit` or closes stdin, one call or
/// event at a time (see [`serve_serial_on`]).
pub fn serve_serial(plugin: impl SerialPlugin) -> Result<()> {
    serve_serial_on(BufReader::new(std::io::stdin()), std::io::stdout(), plugin)
}

/// Serves `plugin` on `input` and `output`. Messages are read on the calling thread and handled
/// in order on another, so the plugin may take its time without blocking the reading.
/// Cancelling and panics are handled as by [`serve_on`].
pub fn serve_serial_on(
    input: impl BufRead,
    output: impl Write + Send + 'static,
    plugin: impl SerialPlugin,
) -> Result<()> {
    serve_lanes(input, output, Arc::new(Locked::new(plugin)), Lanes::SERIAL)
}

/// Serves `plugin` on `input` and `output`, its work spread over `lanes`.
pub(crate) fn serve_lanes(
    mut input: impl BufRead,
    output: impl Write + Send + 'static,
    plugin: Arc<dyn Plugin>,
    lanes: Lanes,
) -> Result<()> {
    let calls = Arc::new(Calls::default());
    *calls.waiting() = Some(HashMap::new());
    let host = Host {
        out: Arc::new(Mutex::new(Box::new(output))),
        calls: Arc::clone(&calls),
    };
    let pool = Pool::start(plugin, host, lanes)?;
    let outcome = loop {
        let frame = match read_frame(&mut input) {
            Ok(Some(frame)) => frame,
            Ok(None) => break Ok(()),
            Err(error) => break Err(error),
        };
        let message = match RpcMessage::decode(&frame) {
            Ok(message) => message,
            Err(error) => break Err(error),
        };
        let job = match message {
            RpcMessage::Request { id, method, params } => Job::Request {
                call: calls.open.begin(id),
                method,
                params,
            },
            RpcMessage::Notification { method, params } => match method.as_str() {
                "exit" => break Ok(()),
                "$/cancelRequest" => {
                    if let Ok(p) = parse::<CancelParams>(params) {
                        calls.open.cancel(&p.id);
                    }
                    continue;
                }
                "plugin/handleEvent" => match parse::<EventParams>(params) {
                    // Pieces of a stream go straight to the call reading it, in order.
                    Ok(p) if p.topic == STREAMED => {
                        calls.streamed(p.event);
                        continue;
                    }
                    Ok(p) => Job::Event {
                        topic: p.topic,
                        event: p.event,
                    },
                    Err(_) => continue,
                },
                _ => continue,
            },
            RpcMessage::Response { id, outcome } => {
                if let Some(RpcId::Number(id)) = id {
                    calls.answered(id, outcome);
                }
                continue;
            }
        };
        if let Err(error) = pool.submit(job) {
            break Err(error);
        }
    };
    // Nothing more will be answered; a request a call waits on ends now.
    calls.close();
    pool.finish();
    outcome
}

/// The piece a `net/streamed` event carries.
fn part_of(event: &Value) -> Option<StreamPart> {
    if let Some(head) = event.get("head") {
        return Some(StreamPart::Head {
            status: head["status"]
                .as_u64()
                .and_then(|s| u16::try_from(s).ok())?,
            reason: head["reason"].as_str().unwrap_or_default().to_string(),
            headers: serde_json::from_value(head["headers"].clone()).unwrap_or_default(),
        });
    }
    if let Some(data) = event.get("data").and_then(Value::as_str) {
        return Some(StreamPart::Data(data.to_string()));
    }
    let sse = event.get("event")?;
    Some(StreamPart::Event {
        event: sse["event"].as_str().unwrap_or("message").to_string(),
        data: sse["data"].as_str().unwrap_or_default().to_string(),
        id: sse["id"].as_str().map(str::to_string),
    })
}

#[cfg(test)]
#[path = "serve_test.rs"]
pub(crate) mod tests;
