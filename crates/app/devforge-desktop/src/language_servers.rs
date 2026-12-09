//! Language servers that plugins declare: the core starts one for a project when a window of
//! the project opens one of its files, keeps the server's documents in step with the editor's,
//! shows the problems it reports and asks it for completions, hovers and definitions.
//!
//! A plugin declares a server by contributing to [`LANGUAGE_SERVER_POINT`]:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.languageServer"]]
//! id = "sample"
//! languageId = "sample"
//! extensions = [".sample"]
//! filenames = ["sample.conf"]
//! # A program of the plugin's package, which its `process` permission names
//! # (`@plugin:bin/{target}/sample-server{exe}`)…
//! command = "bin/{target}/sample-server{exe}"
//! args = ["--stdio"]
//! # …or the plugin's code, asked `launch` (`{project, server}`) for
//! # `{command, args?, env?, cwd?, initializationOptions?, settings?}`, `command` an absolute
//! # path, or for `{waiting: true}` while what the server needs is not there yet.
//! # impl = "sample-server"
//! initializationOptions = {}
//! ```
//!
//! One server runs per project folder and declaration, started on a thread of its own the
//! first time a window of the project opens a matching file, and stopped when the project's
//! last window closes or the plugin goes. A server that ends on its own is started again, at
//! most [`MAX_FAILURES`] times.
//!
//! `settings` answer the server's `workspace/configuration` (by section) and are sent with
//! `workspace/didChangeConfiguration` once it runs. The plugin's own process may change them
//! with `language/configure` (`{project, server, settings}`), and, after answering `waiting`,
//! has the server started with `language/start` (`{project, server}`).
//!
//! Its problems become the document's decoration layer `lsp:<plugin>/<id>`. The page asks
//! `language/info` (`{id}`), `language/completion` (`{id, version, offset, trigger?}`),
//! `language/hover` and `language/definition` (`{id, version, offset}`), offsets in UTF-16
//! of the document at `version`; sessions hear `language/changed` (`{id}`) when what a
//! document's servers can do changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::time::Duration;

use devforge_base::{Error, PluginId, Result};
use devforge_core::{DocumentId, DocumentSnapshot};
use devforge_lsp_bridge::features::{self, Completions};
use devforge_lsp_bridge::sync::wants_saves;
use devforge_lsp_bridge::{
    Change, LanguageServer, ServerCommand, ServerEvents, ServerOptions, SyncKind, SyncedDocument,
    file_uri, sync_kind,
};
use devforge_plugin_manifest::Manifest;
use devforge_protocol::{Endpoint, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::decorations::{ByteDiagnostic, Decorations, Severity};
use crate::documents::{ChangedParams, Documents};
use crate::projects::Shell;
use crate::sessions::{Listeners, from_value, lock, to_value};

/// The platform's extension point for language servers.
pub const LANGUAGE_SERVER_POINT: &str = "org.devlive.devforge.platform.languageServer";
/// The method of a plugin's code that says how to start its server.
pub const LAUNCH: &str = "launch";
/// Sent to every session when what a document's servers can do changes: `{id}`.
pub const CHANGED: &str = "language/changed";
/// How often a server that ends on its own is started again.
pub const MAX_FAILURES: usize = 3;
/// How long a server may take to start.
const START_TIMEOUT: Duration = Duration::from_secs(180);
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(10);
const HOVER_TIMEOUT: Duration = Duration::from_secs(5);
const DEFINITION_TIMEOUT: Duration = Duration::from_secs(10);

/// How a server is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    /// A program of the plugin's package.
    Program { program: PathBuf, args: Vec<String> },
    /// What the plugin's code says.
    Code { implementation: String },
}

/// One server, as its plugin's manifest declares it.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerDef {
    pub plugin: PluginId,
    pub id: String,
    /// The protocol's language id of its documents, such as `java`.
    pub language_id: String,
    pub extensions: Vec<String>,
    pub filenames: Vec<String>,
    pub launch: Launch,
    pub initialization_options: Value,
}

impl ServerDef {
    /// Whether the server takes the file at `path`: by its whole name or its ending, ignoring
    /// case.
    pub fn takes(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
            return false;
        };
        self.filenames.iter().any(|f| f.to_lowercase() == name)
            || self.extensions.iter().any(|e| {
                let e = e.to_lowercase();
                name.ends_with(&e) && name.len() > e.len()
            })
    }

    /// The decoration layer of its problems.
    pub fn layer(&self) -> String {
        format!("lsp:{}/{}", self.plugin, self.id)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ServerPayload {
    id: String,
    language_id: String,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    filenames: Vec<String>,
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default, rename = "impl")]
    implementation: Option<String>,
    #[serde(default)]
    initialization_options: Value,
}

fn invalid(plugin: &PluginId, reason: impl Into<String>) -> Error {
    Error::new("plugin.contribution.invalid")
        .with("plugin", plugin.as_str())
        .with("contribution", LANGUAGE_SERVER_POINT)
        .with("reason", reason.into())
}

/// A language server extension of the plugin installed at `location`.
pub fn server_def(manifest: &Manifest, location: &Path, payload: &Value) -> Result<ServerDef> {
    let plugin = manifest.id();
    let parsed: ServerPayload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(plugin, e.to_string()))?;
    if parsed.id.is_empty() || parsed.language_id.is_empty() {
        return Err(invalid(plugin, "id and languageId must not be empty"));
    }
    if parsed.extensions.is_empty() && parsed.filenames.is_empty() {
        return Err(invalid(plugin, "no extensions or filenames"));
    }
    let launch = match (parsed.command, parsed.implementation) {
        (Some(command), None) => {
            let grant = format!("@plugin:{command}");
            if !manifest.permissions.process.contains(&grant) {
                return Err(Error::new("plugin.language-server.not-permitted")
                    .with("plugin", plugin.as_str())
                    .with("command", command));
            }
            let program = devforge_process_host::resolve_entry(location, &command)
                .map_err(|e| invalid(plugin, "command").caused_by(e))?;
            Launch::Program {
                program,
                args: parsed.args,
            }
        }
        (None, Some(implementation)) if parsed.args.is_empty() => Launch::Code { implementation },
        _ => {
            return Err(invalid(
                plugin,
                "exactly one of command (with args) and impl",
            ));
        }
    };
    Ok(ServerDef {
        plugin: plugin.clone(),
        id: parsed.id,
        language_id: parsed.language_id,
        extensions: parsed.extensions,
        filenames: parsed.filenames,
        launch,
        initialization_options: parsed.initialization_options,
    })
}

/// Calls `method` of the code `implementation` of a plugin with `args`.
pub type Caller = dyn Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync;

/// A server is known by its project folder, plugin and id.
type Key = (PathBuf, PluginId, String);

/// A server that runs, with the documents it knows.
struct Running {
    def: ServerDef,
    server: LanguageServer,
    kind: SyncKind,
    documents: Mutex<HashMap<DocumentId, SyncedDocument>>,
    /// Set when the IDE stops it, so its end is not a failure.
    stopping: AtomicBool,
}

impl Running {
    fn open(&self, snapshot: &DocumentSnapshot) {
        let Some(path) = snapshot.path.to_local() else {
            return;
        };
        let mut documents = lock(&self.documents);
        if documents.contains_key(&snapshot.id) {
            return;
        }
        let document = SyncedDocument::new(
            file_uri(&path),
            self.def.language_id.clone(),
            version(snapshot.version),
            snapshot.text.to_string(),
        );
        if let Err(error) = self
            .server
            .notify("textDocument/didOpen", document.open_params())
        {
            tracing::warn!(server = self.server.name(), %error, "a language server missed a document");
            return;
        }
        documents.insert(snapshot.id, document);
    }

    fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.server.shutdown();
    }

    /// Whether the server says it offers `provider` (`completionProvider`…).
    fn offers(&self, provider: &str) -> bool {
        let value = &self.server.capabilities()[provider];
        !value.is_null() && value != &Value::Bool(false)
    }
}

fn version(version: u64) -> i64 {
    i64::try_from(version).unwrap_or(i64::MAX)
}

enum Slot {
    /// Being started; the documents to open once it runs.
    Starting(Vec<DocumentId>),
    Ready(Arc<Running>),
}

#[derive(Default)]
struct State {
    servers: HashMap<Key, Slot>,
    /// Servers whose plugin said to wait; they start on its `language/start`.
    parked: std::collections::HashSet<Key>,
    /// The settings each server is configured with.
    settings: HashMap<Key, Value>,
    /// How often each server ended on its own or failed to start.
    failures: HashMap<Key, usize>,
    /// The project folder each window shows, as last seen.
    windows: HashMap<String, PathBuf>,
}

pub struct LanguageServers {
    defs: RwLock<Vec<ServerDef>>,
    state: Mutex<State>,
    documents: Arc<Documents>,
    decorations: Arc<Decorations>,
    shell: Arc<dyn Shell>,
    caller: OnceLock<Box<Caller>>,
    listeners: Listeners,
    /// Itself, for the threads and server events that outlive a call.
    this: Weak<Self>,
}

impl std::fmt::Debug for LanguageServers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanguageServers")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

/// What one server tells the IDE.
struct Events {
    servers: Weak<LanguageServers>,
    key: Key,
}

impl ServerEvents for Events {
    fn notification(&self, method: &str, params: Value) {
        let Some(servers) = self.servers.upgrade() else {
            return;
        };
        match method {
            "textDocument/publishDiagnostics" => servers.diagnostics(&self.key, &params),
            "window/logMessage" | "window/showMessage" => {
                let message = params["message"].as_str().unwrap_or_default();
                tracing::debug!(server = self.key.2, "{message}");
            }
            _ => {}
        }
    }

    fn configuration(&self, items: &[Value]) -> Vec<Value> {
        let settings = self
            .servers
            .upgrade()
            .and_then(|servers| lock(&servers.state).settings.get(&self.key).cloned())
            .unwrap_or_default();
        items
            .iter()
            .map(|item| section(&settings, item["section"].as_str()))
            .collect()
    }

    fn exited(&self) {
        if let Some(servers) = self.servers.upgrade() {
            servers.exited(&self.key);
        }
    }
}

impl LanguageServers {
    pub fn new(
        documents: Arc<Documents>,
        decorations: Arc<Decorations>,
        shell: Arc<dyn Shell>,
    ) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            defs: RwLock::default(),
            state: Mutex::default(),
            documents,
            decorations,
            shell,
            caller: OnceLock::new(),
            listeners: Listeners::default(),
            this: this.clone(),
        })
    }

    /// How plugins' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    /// Has `documents` tell this service of every open, change, save and close.
    pub fn follow(self: &Arc<Self>, documents: &Documents) {
        let this = Arc::downgrade(self);
        documents.on_opened(move |window, snapshot| {
            if let Some(this) = this.upgrade() {
                this.opened(window, snapshot);
            }
        });
        let this = Arc::downgrade(self);
        documents.on_changed(move |change| {
            if let Some(this) = this.upgrade() {
                this.changed(change);
            }
        });
        let this = Arc::downgrade(self);
        documents.on_saved(move |path| {
            if let Some(this) = this.upgrade() {
                this.saved(path);
            }
        });
        let this = Arc::downgrade(self);
        documents.on_closed(move |id| {
            if let Some(this) = this.upgrade() {
                this.closed(id);
            }
        });
    }

    pub fn add(&self, def: ServerDef) {
        self.defs
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(def);
    }

    /// Forgets the servers of `plugin` and stops those that run.
    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.defs
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.plugin != plugin);
        self.stop_where(|key| &key.1 == plugin);
    }

    /// The servers declared for the file at `path`.
    pub fn defs_for(&self, path: &Path) -> Vec<ServerDef> {
        self.defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|d| d.takes(path))
            .cloned()
            .collect()
    }

    fn running(&self) -> Vec<Arc<Running>> {
        lock(&self.state)
            .servers
            .values()
            .filter_map(|slot| match slot {
                Slot::Ready(running) => Some(Arc::clone(running)),
                Slot::Starting(_) => None,
            })
            .collect()
    }

    /// Window `window` opened `snapshot`: its servers learn of it, started first if need be.
    pub fn opened(&self, window: &str, snapshot: &DocumentSnapshot) {
        let Some(root) = self.shell.project_of(window) else {
            return;
        };
        let Some(path) = snapshot.path.to_local() else {
            return;
        };
        let defs = self.defs_for(&path);
        let mut start = Vec::new();
        let mut open = Vec::new();
        {
            let mut state = lock(&self.state);
            state.windows.insert(window.to_string(), root.clone());
            for def in defs {
                let key = (root.clone(), def.plugin.clone(), def.id.clone());
                let failed = state.failures.get(&key).copied().unwrap_or(0) >= MAX_FAILURES;
                match state.servers.get_mut(&key) {
                    Some(Slot::Ready(running)) => open.push(Arc::clone(running)),
                    Some(Slot::Starting(waiting)) => waiting.push(snapshot.id),
                    None if failed => {}
                    None => {
                        state
                            .servers
                            .insert(key.clone(), Slot::Starting(vec![snapshot.id]));
                        start.push((key, def));
                    }
                }
            }
        }
        for running in open {
            running.open(snapshot);
        }
        for (key, def) in start {
            self.start(key, def);
        }
    }

    /// Starts the server of `key` on a thread of its own.
    fn start(&self, key: Key, def: ServerDef) {
        let this = self.this.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("lsp-start {}", def.id))
            .spawn(move || {
                if let Some(this) = this.upgrade() {
                    this.run(key, def);
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "a language server was not started");
        }
    }

    /// How to start `def` for the project at `root`.
    fn command(&self, def: &ServerDef, root: &Path) -> Result<Option<Launched>> {
        match &def.launch {
            Launch::Program { program, args } => Ok(Some(Launched {
                command: ServerCommand {
                    program: program.clone(),
                    args: args.clone(),
                    env: Vec::new(),
                    cwd: root.to_path_buf(),
                },
                initialization_options: def.initialization_options.clone(),
                settings: Value::Null,
            })),
            Launch::Code { implementation } => {
                let caller = self
                    .caller
                    .get()
                    .ok_or_else(|| Error::new("language.unavailable"))?;
                let args = json!({ "project": root.display().to_string(), "server": def.id });
                let answer = caller(&def.plugin, implementation, LAUNCH, &args)?;
                launch_answer(def, root, &answer)
            }
        }
    }

    fn run(&self, key: Key, def: ServerDef) {
        let launched = match self.command(&def, &key.0) {
            Ok(Some(launched)) => Ok(launched),
            // The plugin starts it when it can.
            Ok(None) => {
                let mut state = lock(&self.state);
                if state.servers.contains_key(&key) {
                    state.parked.insert(key);
                }
                return;
            }
            Err(error) => Err(error),
        };
        let started = launched.and_then(|launched| {
            if !launched.settings.is_null() {
                lock(&self.state)
                    .settings
                    .insert(key.clone(), launched.settings);
            }
            let options = ServerOptions {
                name: format!("{}/{}", def.plugin, def.id),
                command: launched.command,
                root: key.0.clone(),
                initialization_options: launched.initialization_options,
                start_timeout: START_TIMEOUT,
            };
            let events = Arc::new(Events {
                servers: self.this.clone(),
                key: key.clone(),
            });
            LanguageServer::start(&options, events)
        });
        let server = match started {
            Ok(server) => server,
            Err(error) => {
                tracing::warn!(plugin = %def.plugin, server = def.id, %error, "a language server did not start");
                let mut state = lock(&self.state);
                state.servers.remove(&key);
                *state.failures.entry(key).or_default() += 1;
                return;
            }
        };
        let settings = lock(&self.state)
            .settings
            .get(&key)
            .cloned()
            .unwrap_or_default();
        if !settings.is_null() {
            let _ = server.notify(
                "workspace/didChangeConfiguration",
                json!({ "settings": settings }),
            );
        }
        let running = Arc::new(Running {
            kind: sync_kind(server.capabilities()),
            def,
            server,
            documents: Mutex::default(),
            stopping: AtomicBool::new(false),
        });
        let waiting = {
            let mut state = lock(&self.state);
            match state.servers.remove(&key) {
                Some(Slot::Starting(waiting)) => {
                    state.servers.insert(key, Slot::Ready(Arc::clone(&running)));
                    waiting
                }
                // Stopped while it started.
                _ => {
                    drop(state);
                    running.stop();
                    return;
                }
            }
        };
        for id in waiting {
            if let Some(snapshot) = self.documents.manager().snapshot(id) {
                running.open(&snapshot);
                self.listeners.notify(CHANGED, json!({ "id": id }));
            }
        }
    }

    /// A document changed: its servers follow.
    pub fn changed(&self, change: &ChangedParams) {
        let changes: Vec<Change> = change
            .changes
            .iter()
            .map(|c| Change {
                from: c.from,
                to: c.to,
                insert: c.insert.clone(),
            })
            .collect();
        let version = version(change.version);
        for running in self.running() {
            let mut documents = lock(&running.documents);
            let Some(document) = documents.get_mut(&change.id) else {
                continue;
            };
            // Opened after this change was made: the text it was sent has it.
            if document.version() >= version {
                continue;
            }
            let params = match document.change(version, &changes, running.kind) {
                Ok(params) => params,
                Err(error) => {
                    tracing::warn!(%error, "a document and its language server parted; sending it whole");
                    let Some(snapshot) = self.documents.manager().snapshot(change.id) else {
                        continue;
                    };
                    document.reset(
                        self::version(snapshot.version),
                        snapshot.text.to_string(),
                        running.kind,
                    )
                }
            };
            if let Some(params) = params
                && let Err(error) = running.server.notify("textDocument/didChange", params)
            {
                tracing::debug!(%error, "a language server missed a change");
            }
        }
    }

    /// The file at `path` was saved: the servers that want to hear it do.
    pub fn saved(&self, path: &Path) {
        let uri = file_uri(path);
        for running in self.running() {
            if !wants_saves(running.server.capabilities()) {
                continue;
            }
            let documents = lock(&running.documents);
            for document in documents.values().filter(|d| d.uri() == uri) {
                let _ = running
                    .server
                    .notify("textDocument/didSave", document.save_params());
            }
        }
    }

    /// Document `id` closed for good.
    pub fn closed(&self, id: DocumentId) {
        for running in self.running() {
            let removed = lock(&running.documents).remove(&id);
            if let Some(document) = removed {
                let _ = running
                    .server
                    .notify("textDocument/didClose", document.close_params());
            }
        }
    }

    /// Window `window` closed: the servers of its project stop if no other window shows it.
    pub fn window_closed(&self, window: &str) {
        let root = {
            let mut state = lock(&self.state);
            let Some(root) = state.windows.remove(window) else {
                return;
            };
            if state.windows.values().any(|other| other == &root) {
                return;
            }
            root
        };
        self.stop_where(|key| key.0 == root);
    }

    /// Stops, off the caller's thread, the servers whose keys `pick` picks.
    fn stop_where(&self, pick: impl Fn(&Key) -> bool) {
        let stopped: Vec<Arc<Running>> = {
            let mut state = lock(&self.state);
            let keys: Vec<Key> = state.servers.keys().filter(|k| pick(k)).cloned().collect();
            keys.into_iter()
                .filter_map(|key| {
                    state.failures.remove(&key);
                    state.parked.remove(&key);
                    state.settings.remove(&key);
                    match state.servers.remove(&key) {
                        Some(Slot::Ready(running)) => Some(running),
                        _ => None,
                    }
                })
                .collect()
        };
        for running in stopped {
            running.stopping.store(true, Ordering::SeqCst);
            self.forget_documents(&running);
            let _ = std::thread::Builder::new()
                .name("lsp-stop".into())
                .spawn(move || running.stop());
        }
    }

    /// Takes back the problems the server reported and tells the documents' editors.
    fn forget_documents(&self, running: &Running) {
        let layer = running.def.layer();
        let ids: Vec<DocumentId> = lock(&running.documents).keys().copied().collect();
        for id in ids {
            self.decorations.clear(id, &layer);
            self.listeners.notify(CHANGED, json!({ "id": id }));
        }
    }

    /// The server of `key` ended: started again unless it was stopped or fails too often.
    fn exited(&self, key: &Key) {
        let (running, again) = {
            let mut state = lock(&self.state);
            let Some(Slot::Ready(running)) = state.servers.get(key) else {
                return;
            };
            if running.stopping.load(Ordering::SeqCst) {
                return;
            }
            let running = Arc::clone(running);
            state.servers.remove(key);
            let failures = state.failures.entry(key.clone()).or_default();
            *failures += 1;
            let again = *failures < MAX_FAILURES;
            let ids: Vec<DocumentId> = lock(&running.documents).keys().copied().collect();
            if again {
                state.servers.insert(key.clone(), Slot::Starting(ids));
            }
            (running, again)
        };
        tracing::warn!(
            server = running.server.name(),
            stderr = running.server.recent_stderr().join("\n"),
            "a language server ended"
        );
        self.forget_documents(&running);
        if again {
            self.start(key.clone(), running.def.clone());
        }
    }

    /// The server of `key` published problems for a document.
    fn diagnostics(&self, key: &Key, params: &Value) {
        let Some(running) = self
            .running()
            .into_iter()
            .find(|r| r.def.plugin == key.1 && r.def.id == key.2 && r.server.root() == key.0)
        else {
            return;
        };
        let Some(uri) = params["uri"].as_str() else {
            return;
        };
        let found = {
            let documents = lock(&running.documents);
            documents
                .iter()
                .find(|(_, d)| d.uri() == uri)
                .map(|(id, d)| (*id, d.clone()))
        };
        let Some((id, document)) = found else {
            return;
        };
        // For an older version: the problems of the newer one are on their way.
        if params["version"]
            .as_i64()
            .is_some_and(|v| v != document.version())
        {
            return;
        }
        let Some(snapshot) = self.documents.manager().snapshot(id) else {
            return;
        };
        if version(snapshot.version) != document.version() {
            return;
        }
        let text = &snapshot.text;
        let problems: Vec<ByteDiagnostic> = features::diagnostics(&document, params)
            .into_iter()
            .filter_map(|d| {
                let range = devforge_text::TextRange::new(
                    text.offset_of_utf16(d.from).ok()?,
                    text.offset_of_utf16(d.to).ok()?,
                );
                Some(ByteDiagnostic {
                    range,
                    severity: match d.severity {
                        "warning" => Severity::Warning,
                        "info" => Severity::Info,
                        "hint" => Severity::Hint,
                        _ => Severity::Error,
                    },
                    message: d.message,
                    source: d.source.or_else(|| Some(running.def.id.clone())),
                    code: d.code,
                })
            })
            .collect();
        if let Err(error) = self
            .decorations
            .set(&snapshot, &running.def.layer(), &[], &problems)
        {
            tracing::debug!(%error, "problems of a language server were dropped");
        }
    }

    /// A server of document `id` that offers `provider`, and the document as it knows it, at
    /// `version`.
    fn server_for(
        &self,
        id: DocumentId,
        version_asked: u64,
        provider: &str,
    ) -> Result<Option<(Arc<Running>, SyncedDocument)>> {
        for running in self.running() {
            if !running.offers(provider) {
                continue;
            }
            let document = lock(&running.documents).get(&id).cloned();
            let Some(document) = document else {
                continue;
            };
            if document.version() != version(version_asked) {
                return Err(Error::new("language.outdated")
                    .with("version", version_asked)
                    .with("known", document.version()));
            }
            return Ok(Some((running, document)));
        }
        Ok(None)
    }

    /// What the servers of document `id` can do: `{servers, completion, hover, definition,
    /// triggerCharacters}`.
    pub fn info(&self, id: DocumentId) -> Value {
        let mut servers = Vec::new();
        let (mut completion, mut hover, mut definition) = (false, false, false);
        let mut triggers: Vec<String> = Vec::new();
        for running in self.running() {
            if !lock(&running.documents).contains_key(&id) {
                continue;
            }
            servers.push(running.server.name().to_string());
            completion |= running.offers("completionProvider");
            hover |= running.offers("hoverProvider");
            definition |= running.offers("definitionProvider");
            for character in features::trigger_characters(running.server.capabilities()) {
                if !triggers.contains(&character) {
                    triggers.push(character);
                }
            }
        }
        json!({
            "servers": servers,
            "completion": completion,
            "hover": hover,
            "definition": definition,
            "triggerCharacters": triggers,
        })
    }

    pub fn completion(
        &self,
        id: DocumentId,
        version: u64,
        offset: usize,
        trigger: Option<&str>,
    ) -> Result<Completions> {
        let Some((running, document)) = self.server_for(id, version, "completionProvider")? else {
            return Ok(Completions {
                items: Vec::new(),
                incomplete: false,
            });
        };
        let params = features::completion_params(&document, offset, trigger);
        let answer =
            running
                .server
                .request("textDocument/completion", params, COMPLETION_TIMEOUT)?;
        Ok(features::completions(&document, offset, &answer))
    }

    pub fn hover(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        let Some((running, document)) = self.server_for(id, version, "hoverProvider")? else {
            return Ok(Value::Null);
        };
        let params = features::position_params(&document, offset);
        let answer = running
            .server
            .request("textDocument/hover", params, HOVER_TIMEOUT)?;
        to_value(&features::hover(&document, &answer))
    }

    pub fn definition(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        let Some((running, document)) = self.server_for(id, version, "definitionProvider")? else {
            return Ok(json!([]));
        };
        let params = features::position_params(&document, offset);
        let answer =
            running
                .server
                .request("textDocument/definition", params, DEFINITION_TIMEOUT)?;
        to_value(&features::targets(&answer))
    }

    /// Answers `plugin`'s own `language/configure` and `language/start` about one of its
    /// servers for a project.
    pub fn plugin_request(&self, plugin: &PluginId, method: &str, params: Value) -> Result<Value> {
        let params: ServerParams = from_value(params)?;
        let declared = self
            .defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|d| &d.plugin == plugin && d.id == params.server)
            .cloned()
            .ok_or_else(|| {
                Error::new("language.server-unknown")
                    .with("plugin", plugin.as_str())
                    .with("server", params.server.as_str())
            })?;
        let key = (params.project, plugin.clone(), params.server);
        match method {
            "language/configure" => {
                let running = {
                    let mut state = lock(&self.state);
                    state.settings.insert(key.clone(), params.settings.clone());
                    match state.servers.get(&key) {
                        Some(Slot::Ready(running)) => Some(Arc::clone(running)),
                        _ => None,
                    }
                };
                if let Some(running) = &running {
                    running.server.notify(
                        "workspace/didChangeConfiguration",
                        json!({ "settings": params.settings }),
                    )?;
                }
                Ok(json!({ "running": running.is_some() }))
            }
            "language/start" => {
                let parked = lock(&self.state).parked.remove(&key);
                if parked {
                    self.start(key, declared);
                }
                Ok(json!({ "started": parked }))
            }
            _ => Err(Error::new("process.rpc.method-not-found").with("method", method)),
        }
    }

    /// Stops every server, waiting for them.
    pub fn stop_all(&self) {
        let all: Vec<Arc<Running>> = {
            let mut state = lock(&self.state);
            state
                .servers
                .drain()
                .filter_map(|(_, slot)| match slot {
                    Slot::Ready(running) => Some(running),
                    Slot::Starting(_) => None,
                })
                .collect()
        };
        // Each gets its grace at the same time.
        std::thread::scope(|scope| {
            for running in &all {
                scope.spawn(|| running.stop());
            }
        });
    }

    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    /// Adds the `language/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("language/info", move |params, _context| {
            let params: IdParams = from_value(params)?;
            Ok(this.info(params.id))
        })?;
        let this = Arc::clone(self);
        router.request("language/completion", move |params, _context| {
            let params: AtParams = from_value(params)?;
            let found = this.completion(
                params.id,
                params.version,
                params.offset,
                params.trigger.as_deref(),
            )?;
            Ok(json!({ "version": params.version, "items": found.items, "incomplete": found.incomplete }))
        })?;
        let this = Arc::clone(self);
        router.request("language/hover", move |params, _context| {
            let params: AtParams = from_value(params)?;
            this.hover(params.id, params.version, params.offset)
        })?;
        let this = Arc::clone(self);
        router.request("language/definition", move |params, _context| {
            let params: AtParams = from_value(params)?;
            this.definition(params.id, params.version, params.offset)
        })?;
        Ok(())
    }
}

/// How a server is to be started.
#[derive(Debug, Clone, PartialEq)]
struct Launched {
    command: ServerCommand,
    initialization_options: Value,
    settings: Value,
}

/// The start of `def` its plugin's code answered; `None` to wait for the plugin.
fn launch_answer(def: &ServerDef, root: &Path, answer: &Value) -> Result<Option<Launched>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        command: PathBuf,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: HashMap<String, String>,
        #[serde(default)]
        cwd: Option<PathBuf>,
        #[serde(default)]
        initialization_options: Option<Value>,
        #[serde(default)]
        settings: Value,
    }
    if answer["waiting"] == json!(true) {
        return Ok(None);
    }
    let parsed: Answer = serde_json::from_value(answer.clone()).map_err(|e| {
        Error::new("language.launch-invalid")
            .with("plugin", def.plugin.as_str())
            .with("reason", e.to_string())
    })?;
    if !parsed.command.is_absolute() {
        return Err(Error::new("language.launch-invalid")
            .with("plugin", def.plugin.as_str())
            .with("reason", "command is not an absolute path"));
    }
    let mut env: Vec<(String, String)> = parsed.env.into_iter().collect();
    env.sort();
    Ok(Some(Launched {
        command: ServerCommand {
            program: parsed.command,
            args: parsed.args,
            env,
            cwd: parsed.cwd.unwrap_or_else(|| root.to_path_buf()),
        },
        initialization_options: parsed
            .initialization_options
            .unwrap_or_else(|| def.initialization_options.clone()),
        settings: parsed.settings,
    }))
}

/// The part of `settings` under the dotted `section`; all of them without one.
pub fn section(settings: &Value, section: Option<&str>) -> Value {
    let Some(section) = section.filter(|s| !s.is_empty()) else {
        return settings.clone();
    };
    section
        .split('.')
        .try_fold(settings, |value, part| value.get(part))
        .cloned()
        .unwrap_or(Value::Null)
}

#[derive(Debug, Deserialize)]
struct ServerParams {
    project: PathBuf,
    server: String,
    #[serde(default)]
    settings: Value,
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: DocumentId,
}

#[derive(Debug, Deserialize)]
struct AtParams {
    id: DocumentId,
    version: u64,
    offset: usize,
    #[serde(default)]
    trigger: Option<String>,
}

#[cfg(test)]
#[path = "language_servers_test.rs"]
mod tests;
