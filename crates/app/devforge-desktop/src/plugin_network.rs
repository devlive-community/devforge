//! Plugins reading from the network as the user set it up: a capability every plugin has,
//! knowing nothing of what the plugins do.
//!
//! A process plugin asks with `net/fetch` (`{url, maxBytes?}`) and gets
//! `{status, contentType, text}`. The request goes through the network settings (proxy, extra
//! certificate authorities; no mirrors), and only to hosts the plugin's manifest grants under
//! `[permissions] network`: literally, as `*.domain`, or through a setting it names
//! (`@settings:<key>`).
//!
//! A plugin downloads a file with `net/download`
//! (`{url, path, checksum?: {algorithm, value}, size?, task?}` → `{path, size, url, mirror}`):
//! resumably, through the mirrors too when a checksum is given, into `path` inside the plugin's
//! own data folder only. With `task` (the key of one of the plugin's running tasks), the task
//! shows the progress, and cancelling it stops the download, keeping what arrived for later.
//! The host must be granted as for `net/fetch`. The user is asked first (see
//! download_consent.rs), by what `component` (`{name, version?, license?, why?, setting?,
//! wanted?}`) says of it, else by the file's name. `asked` says they chose exactly this
//! download just now, as when installing an SDK they picked, and is not for anything else.
//!
//! `net/allow` (`{components: [{name, urls, …} | {resource, onBehalfOf?, …}]}` → `{allowed:
//! [bool]}`) asks about several at once, before they are downloaded.
//!
//! A plugin sends a request of its own with `net/request` (`{method, url, headers?: [[name,
//! value]], body?, bodyBase64?, keepRedirects?, maxBytes?}`) and gets the server's answer whatever its status: `{status,
//! reason, headers: [[name, value]], body, binary, truncated, millis}`, `body` the text of up to
//! `maxBytes` bytes (`binary` when they are not UTF-8, `truncated` when there were more). The
//! host must be granted as for `net/fetch`; an HTTP client asks for every host (`*`).
//! `bodyBase64` is a body that is not text; `keepRedirects` answers a redirect as it is.
//!
//! A plugin reads an answer while it arrives with `net/stream` (`{stream, method, url,
//! headers?, body?, sse?, timeoutMs?}`, `stream` a name the plugin picks): the host sends the
//! plugin `net/streamed` events — first `{stream, head: {status, reason, headers}}`, then
//! `{stream, data}` with each piece of the body as text, or, with `sse` and a
//! `text/event-stream` answer, `{stream, event: {event, data, id}}` per server-sent event — and
//! answers the request once the body ended: `{bytes, millis, cancelled}`. The notification
//! `net/cancel` (`{stream}`) stops reading. `timeoutMs` caps the whole body (default 10 minutes,
//! at most an hour). The host must be granted as for `net/fetch`.
//!
//! All four take `onBehalfOf` (a plugin id): the hosts granted to that plugin then count instead of
//! the caller's, when that plugin contributes an extension to a point the caller declares. So a
//! plugin that installs what its contributors offer reaches the hosts each contributor asked for,
//! and no others.
//!
//! Errors: `net.url-invalid` (`url`), `net.stream-busy` (`stream`), `net.denied` (`plugin`, `host`), `net.limit-invalid`
//! (`limit`), `net.path-outside` (`path`), `net.no-data` (`plugin`), `net.checksum-unknown`
//! (`algorithm`), `net.not-contributor` (`plugin`, `contributor`), `task.cancelled`, and the
//! downloader's `download.*` codes.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_download::{Algorithm, Checksum, DownloadRequest};
use devforge_plugin_manifest::{HostGrant, setting_hosts, url_host};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::download_consent::{Component as Wanted, DownloadConsent};
use crate::downloads::Downloads;
use crate::downloads::{ASKING, LOADED, LOADING, megabytes};
use crate::sessions::lock;
use crate::settings::SettingsService;
use crate::tasks::Tasks;

/// How often a download tells its task how far it got.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// How long a streamed body may take unless the call says otherwise, and at most.
pub const DEFAULT_STREAM_TIMEOUT: Duration = Duration::from_secs(10 * 60);
pub const MAX_STREAM_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// The event a streaming plugin is told of its answer with.
pub const STREAMED: &str = "net/streamed";

/// How much a response may hold unless the call says otherwise.
pub const DEFAULT_LIMIT: u64 = 4 << 20;
/// The most a call may ask for.
pub const MAX_LIMIT: u64 = 32 << 20;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FetchParams {
    url: String,
    #[serde(default)]
    max_bytes: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestParams {
    method: String,
    url: String,
    #[serde(default)]
    headers: Vec<(String, String)>,
    #[serde(default)]
    body: Option<String>,
    /// A body that is not text, instead of `body`.
    #[serde(default)]
    body_base64: Option<String>,
    /// Whether to answer a redirect as it is.
    #[serde(default)]
    keep_redirects: bool,
    #[serde(default)]
    max_bytes: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StreamParams {
    stream: String,
    method: String,
    url: String,
    #[serde(default)]
    headers: Vec<(String, String)>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    sse: bool,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct CancelParams {
    stream: String,
}

#[derive(Debug, Deserialize)]
struct ChecksumParams {
    algorithm: String,
    value: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DownloadParams {
    url: String,
    path: String,
    #[serde(default)]
    checksum: Option<ChecksumParams>,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    task: Option<String>,
    #[serde(default)]
    component: Option<Wanted>,
    #[serde(default)]
    asked: bool,
}

#[derive(Debug)]
pub struct PluginNetwork {
    downloads: Arc<Downloads>,
    settings: Arc<SettingsService>,
    /// Where downloads report progress; none in tests that do not look.
    tasks: Option<Arc<Tasks>>,
    /// Asks the user before anything is downloaded; none in tests that do not look.
    consent: Option<Arc<DownloadConsent>>,
    /// Downloads running for plugins' tasks, to stop when the task is cancelled.
    running: Mutex<HashMap<(PluginId, String), CancellationToken>>,
    /// Streams being read for plugins, by the name each plugin gave.
    streams: Mutex<HashMap<(PluginId, String), CancellationToken>>,
}

impl PluginNetwork {
    pub fn new(downloads: Arc<Downloads>, settings: Arc<SettingsService>) -> Self {
        Self {
            downloads,
            settings,
            tasks: None,
            consent: None,
            running: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
        }
    }

    /// Lets downloads show their progress on the plugin's task.
    #[must_use]
    pub fn with_tasks(mut self, tasks: Arc<Tasks>) -> Self {
        self.tasks = Some(tasks);
        self
    }

    /// Has the user asked before a download.
    #[must_use]
    pub fn with_consent(mut self, consent: Arc<DownloadConsent>) -> Self {
        self.consent = Some(consent);
        self
    }

    pub fn consent(&self) -> Option<&Arc<DownloadConsent>> {
        self.consent.as_ref()
    }

    /// The user cancelled `plugin`'s task `key`: stops the download running for it.
    pub fn task_cancelled(&self, plugin: &PluginId, key: &str) {
        if let Some(token) = lock(&self.running).get(&(plugin.clone(), key.to_string())) {
            token.cancel();
        }
    }

    /// Answers a plugin's `net/download`. `grants` are its `network` permissions and `data`
    /// its own data folder.
    pub fn download(
        &self,
        plugin: &PluginId,
        grants: &[String],
        data: Option<&Path>,
        params: Value,
    ) -> Result<Value> {
        let params: DownloadParams = crate::sessions::from_value(params)?;
        self.check(plugin, grants, &params.url)?;
        let data = data.ok_or_else(|| Error::new("net.no-data").with("plugin", plugin.as_str()))?;
        let dest = inside(data, &params.path)?;
        let there = dest.is_file();
        let mut request = DownloadRequest::new(params.url.clone(), dest);
        request.size = params.size;
        if let Some(checksum) = &params.checksum {
            let algorithm = match checksum.algorithm.to_ascii_lowercase().as_str() {
                "sha256" | "sha-256" => Algorithm::Sha256,
                "sha512" | "sha-512" => Algorithm::Sha512,
                other => {
                    return Err(Error::new("net.checksum-unknown").with("algorithm", other));
                }
            };
            request.checksum = Some(Checksum::new(algorithm, &checksum.value)?);
        }
        let token = CancellationToken::new();
        let key = params.task.clone().map(|task| (plugin.clone(), task));
        if let Some(key) = &key {
            lock(&self.running).insert(key.clone(), token.clone());
        }
        let say = |text: &str, values: &[(&str, String)]| {
            if let (Some(tasks), Some(task)) = (&self.tasks, &params.task) {
                tasks.say(plugin, task, text, values);
            }
        };
        let agreed = match &self.consent {
            Some(consent) if !params.asked && !there => {
                let waiting = |name: &str| say(ASKING, &[("name", name.into())]);
                consent.require(plugin, wanted(&params), &token, &waiting)
            }
            _ => Ok(()),
        };
        if agreed.is_ok() && !there {
            say(LOADING, &[("url", params.url.clone())]);
        }
        let mut last = Instant::now() - PROGRESS_EVERY;
        let mut progress = |p: devforge_download::Progress| {
            let (Some(tasks), Some(task)) = (&self.tasks, &params.task) else {
                return;
            };
            let finished = p.total.is_some_and(|total| p.downloaded >= total);
            if last.elapsed() < PROGRESS_EVERY && !finished {
                return;
            }
            last = Instant::now();
            #[allow(clippy::cast_precision_loss)]
            let fraction = p
                .total
                .filter(|total| *total > 0)
                .map(|total| (p.downloaded as f64 / total as f64).min(1.0) as f32);
            tasks.plugin_notification(
                plugin,
                "task/progress",
                json!({ "key": task, "fraction": fraction }),
            );
        };
        let outcome = agreed
            .and_then(|()| self.downloads.downloader())
            .and_then(|downloader| downloader.download(&request, &token, &mut progress));
        if let Some(key) = &key {
            lock(&self.running).remove(key);
        }
        let downloaded = outcome?;
        if !there {
            say(LOADED, &[("size", megabytes(downloaded.size))]);
        }
        Ok(json!({
            "path": downloaded.path,
            "size": downloaded.size,
            "url": downloaded.url,
            "mirror": downloaded.mirror,
        }))
    }

    /// Fails unless `grants` (the plugin's `network` permissions) cover `url`'s host.
    pub fn check(&self, plugin: &PluginId, grants: &[String], url: &str) -> Result<()> {
        let host = url_host(url).ok_or_else(|| Error::new("net.url-invalid").with("url", url))?;
        let granted = grants
            .iter()
            .filter_map(|grant| HostGrant::parse(grant))
            .any(|grant| match grant {
                HostGrant::Setting(key) => {
                    setting_hosts(self.settings.settings().get(&key)).contains(&host)
                }
                literal => literal.matches(&host),
            });
        if granted {
            Ok(())
        } else {
            Err(Error::new("net.denied")
                .with("plugin", plugin.as_str())
                .with("host", host))
        }
    }

    /// Answers a plugin's `net/fetch`; `grants` are its `network` permissions.
    pub fn fetch(&self, plugin: &PluginId, grants: &[String], params: Value) -> Result<Value> {
        let params: FetchParams = crate::sessions::from_value(params)?;
        let limit = params.max_bytes.unwrap_or(DEFAULT_LIMIT);
        if limit == 0 || limit > MAX_LIMIT {
            return Err(Error::new("net.limit-invalid").with("limit", limit));
        }
        self.check(plugin, grants, &params.url)?;
        let read = self
            .downloads
            .downloader()?
            .read_small(&params.url, limit)?;
        Ok(json!({
            "status": read.status,
            "contentType": read.content_type,
            "text": String::from_utf8_lossy(&read.body),
        }))
    }

    /// Answers a plugin's `net/request`; `grants` are its `network` permissions.
    pub fn request(&self, plugin: &PluginId, grants: &[String], params: Value) -> Result<Value> {
        let params: RequestParams = crate::sessions::from_value(params)?;
        let limit = params.max_bytes.unwrap_or(DEFAULT_LIMIT);
        if limit == 0 || limit > MAX_LIMIT {
            return Err(Error::new("net.limit-invalid").with("limit", limit));
        }
        self.check(plugin, grants, &params.url)?;
        let body = match params.body_base64 {
            Some(encoded) => {
                let bytes = base64::engine::general_purpose::STANDARD.decode(encoded);
                Some(bytes.map_err(|e| {
                    Error::new("download.request-invalid").with("reason", e.to_string())
                })?)
            }
            None => params.body.map(String::into_bytes),
        };
        let request = devforge_download::HttpRequest {
            method: params.method,
            url: params.url,
            headers: params.headers,
            body,
            keep_redirects: params.keep_redirects,
        };
        let answer = self.downloads.downloader()?.send(&request, limit)?;
        let (body, binary) = match String::from_utf8(answer.body) {
            Ok(text) => (text, false),
            Err(error) => (String::from_utf8_lossy(error.as_bytes()).to_string(), true),
        };
        Ok(json!({
            "status": answer.status,
            "reason": answer.reason,
            "headers": answer.headers,
            "body": body,
            "binary": binary,
            "truncated": answer.truncated,
            "millis": u64::try_from(answer.elapsed.as_millis()).unwrap_or(u64::MAX),
        }))
    }
}

impl PluginNetwork {
    /// Answers a plugin's `net/stream`; `grants` are its `network` permissions and `tell`
    /// sends the plugin a `net/streamed` event.
    pub fn stream(
        &self,
        plugin: &PluginId,
        grants: &[String],
        params: Value,
        tell: &dyn Fn(Value),
    ) -> Result<Value> {
        let params: StreamParams = crate::sessions::from_value(params)?;
        let limit = params
            .timeout_ms
            .map_or(DEFAULT_STREAM_TIMEOUT, Duration::from_millis);
        if limit.is_zero() || limit > MAX_STREAM_TIMEOUT {
            return Err(Error::new("net.limit-invalid").with(
                "limit",
                u64::try_from(limit.as_millis()).unwrap_or(u64::MAX),
            ));
        }
        self.check(plugin, grants, &params.url)?;
        let key = (plugin.clone(), params.stream.clone());
        let token = CancellationToken::new();
        {
            let mut streams = lock(&self.streams);
            if streams.contains_key(&key) {
                return Err(Error::new("net.stream-busy").with("stream", params.stream.as_str()));
            }
            streams.insert(key.clone(), token.clone());
        }
        let request = devforge_download::HttpRequest {
            method: params.method,
            url: params.url,
            headers: params.headers,
            body: params.body.map(String::into_bytes),
            ..devforge_download::HttpRequest::default()
        };
        let name = params.stream;
        let events: std::cell::RefCell<Option<devforge_download::SseParser>> =
            std::cell::RefCell::new(None);
        let mut text = Utf8Pieces::default();
        let outcome = self.downloads.downloader().and_then(|downloader| {
            downloader.stream(
                &request,
                limit,
                &token,
                &mut |head| {
                    let event_stream = head.headers.iter().any(|(name, value)| {
                        name == "content-type" && value.trim_start().starts_with("text/event-stream")
                    });
                    if params.sse && event_stream {
                        *events.borrow_mut() = Some(devforge_download::SseParser::new());
                    }
                    tell(json!({
                        "stream": name,
                        "head": { "status": head.status, "reason": head.reason, "headers": head.headers },
                    }));
                },
                &mut |piece| match events.borrow_mut().as_mut() {
                    Some(parser) => {
                        for event in parser.push(piece) {
                            tell(json!({
                                "stream": name,
                                "event": { "event": event.event, "data": event.data, "id": event.id },
                            }));
                        }
                    }
                    None => {
                        let data = text.push(piece);
                        if !data.is_empty() {
                            tell(json!({ "stream": name, "data": data }));
                        }
                    }
                },
            )
        });
        lock(&self.streams).remove(&key);
        let streamed = outcome?;
        let rest = text.finish();
        if !rest.is_empty() {
            tell(json!({ "stream": name, "data": rest }));
        }
        Ok(json!({
            "bytes": streamed.bytes,
            "millis": u64::try_from(streamed.elapsed.as_millis()).unwrap_or(u64::MAX),
            "cancelled": streamed.cancelled,
        }))
    }

    /// A plugin's `net/cancel`: stops reading its stream, if it still runs.
    pub fn cancel_stream(&self, plugin: &PluginId, params: Value) {
        if let Ok(params) = crate::sessions::from_value::<CancelParams>(params)
            && let Some(token) = lock(&self.streams).get(&(plugin.clone(), params.stream))
        {
            token.cancel();
        }
    }
}

/// Text from pieces of UTF-8 that may split a character between them.
#[derive(Debug, Default)]
struct Utf8Pieces {
    carry: Vec<u8>,
}

impl Utf8Pieces {
    /// The text `piece` completes; an unfinished character at its end waits for the next.
    fn push(&mut self, piece: &[u8]) -> String {
        self.carry.extend_from_slice(piece);
        let complete = match std::str::from_utf8(&self.carry) {
            Ok(_) => self.carry.len(),
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            Err(_) => self.carry.len(),
        };
        let rest = self.carry.split_off(complete);
        let text = String::from_utf8_lossy(&self.carry).into_owned();
        self.carry = rest;
        text
    }

    fn finish(&mut self) -> String {
        String::from_utf8_lossy(&std::mem::take(&mut self.carry)).into_owned()
    }
}

/// Whose network grants count for `caller`'s request: `onBehalfOf` when it names a plugin.
pub fn granted_to(caller: &PluginId, params: &Value) -> Result<PluginId> {
    match params.get("onBehalfOf").and_then(Value::as_str) {
        Some(other) => PluginId::parse(other),
        None => Ok(caller.clone()),
    }
}

/// What the user is asked about before `params` are downloaded.
fn wanted(params: &DownloadParams) -> Wanted {
    let mut wanted = params.component.clone().unwrap_or_default();
    if wanted.name.is_empty() {
        let path = params.url.split(['?', '#']).next().unwrap_or_default();
        wanted.name = path.rsplit('/').next().unwrap_or_default().to_string();
    }
    if wanted.urls.is_empty() {
        wanted.size = wanted.size.or(params.size);
    }
    // Exactly what is downloaded, whatever the component says of itself.
    if !wanted.urls.contains(&params.url) {
        wanted.urls = vec![params.url.clone()];
    }
    wanted
}

/// `path` (relative, without `..`) inside `data`.
fn inside(data: &Path, path: &str) -> Result<PathBuf> {
    let relative = Path::new(path);
    let plain = !path.is_empty()
        && relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    if plain {
        Ok(data.join(relative))
    } else {
        Err(Error::new("net.path-outside").with("path", path))
    }
}

#[cfg(test)]
#[path = "plugin_network_test.rs"]
mod tests;
