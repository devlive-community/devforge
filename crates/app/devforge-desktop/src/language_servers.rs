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
//! `folders` of a launch names the folders of the project the server works on, such as the
//! builds in it, when that is not the project's own. What the server is busy with is shown as a
//! task (see [`crate::server_works`]), with the messages of the notifications named by `logs`, or
//! else those of `window/logMessage`. A server that gives the text of libraries' files has them
//! read from it (see [`crate::server_files`]), under the endings of `shownAs`.
//!
//! `settings` answer the server's `workspace/configuration` (by section) and are sent with
//! `workspace/didChangeConfiguration` once it runs. A plugin whose server the user has to install
//! answers `{missing: <text key>}` instead of `waiting`: the windows of the project are told that
//! text, with a button to the plugin's settings, until the server starts. `action` (`{id,
//! label}`) adds a button, such as one that downloads it after all.
//! The plugin's own process may change the settings
//! with `language/configure` (`{project, server, settings}`), and, after answering `waiting`,
//! has the server started with `language/start` (`{project, server}`), which also starts again
//! a server that gave up, after the plugin dealt with what stopped it. It runs one of the
//! server's commands with `language/execute` (`{project, server, command, arguments?}`, the
//! answer of `workspace/executeCommand`), the server started first and waited for when it is
//! not running (`language.server-failed` when it does not start). It sends the server a
//! request of its own with `language/request` (`{project?, server, method, params}`): to the
//! project's server, or without a project to any running one (`language.server-not-running`
//! when none); the lifecycle and document sync stay the core's.
//!
//! When several servers take a document, capability routing (see
//! [`crate::capability_routes`]) says which is asked first for what; `language/routes` lists
//! the choices.
//!
//! A server that does not start is told to the windows of its project with `language/failed`
//! (`{plugin, server, name, error}`, `name` the plugin's name text).
//!
//! Its problems become the document's decoration layer `lsp:<plugin>/<id>`. The page asks
//! `language/info` (`{id}`), `language/completion` (`{id, version, offset, trigger?}`),
//! `language/hover`, `language/definition`, `language/implementation`,
//! `language/typeDefinition` and `language/references` (`{id, version, offset}`), offsets in UTF-16
//! of the document at `version`. `language/hierarchy` (`{id, version, offset, kind}`, `kind`
//! `type` or `call`) answers the hierarchy's items at `offset`, and `language/hierarchyChildren`
//! (`{id, kind, direction, provider, data}`, from an item it answered) what is under an item:
//! `supertypes` or `subtypes` of a type, `incoming` (callers) or `outgoing` (callees) calls.
//! `language/signatureHelp` (`{id, version, offset, trigger?}`) answers `{version, help}`, the
//! parameters of the call at `offset`; `language/inlayHints` (`{id, version, from, to}`)
//! answers `{version, hints}`, the hints of that range; `language/outline` (`{id, version}`)
//! answers `{version, outline}`, what the file declares, for one whose plugin gives no outline
//! with its structure. Offsets are in UTF-16
//! of the document at `version`; sessions hear `language/changed` (`{id}`) when what a
//! document's servers can do changes.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::time::Duration;

use devforge_base::path::file_name_is;
use devforge_base::{Error, PluginId, Result};
use devforge_core::{DocumentId, DocumentSnapshot};
use devforge_lsp_bridge::features::{self, Completions};
use devforge_lsp_bridge::sync::wants_saves;
use devforge_lsp_bridge::uri::{location_path, opaque_uri};
use devforge_lsp_bridge::{
    Change, LanguageServer, ServerCommand, ServerEvents, ServerOptions, SyncKind, SyncedDocument,
    file_uri, sync_kind,
};
use devforge_plugin_manifest::Manifest;
use devforge_protocol::{Endpoint, Router};
use devforge_vfs::VfsPath;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::capability_routes::{self, RouteDef, Routes};
use crate::decorations::{ByteDiagnostic, Decorations, Severity};
use crate::documents::{ChangedParams, Documents};
use crate::language_services::{self, ServedDocument, ServiceDef};
use crate::projects::Shell;
use crate::server_files::ServerFiles;
use crate::server_works::ServerWorks;
use crate::sessions::{Listeners, from_value, lock, to_value};
use crate::settings::SettingsService;
use crate::structure::Structures;

/// The platform's extension point for language servers.
pub const LANGUAGE_SERVER_POINT: &str = "org.devlive.devforge.platform.languageServer";
/// How long a server may take to give the text of a library's file.
const CONTENT_TIMEOUT: Duration = Duration::from_secs(30);
/// The method of a plugin's code that says how to start its server.
pub const LAUNCH: &str = "launch";
/// Sent to every session when what a document's servers can do changes: `{id}`.
pub const CHANGED: &str = "language/changed";
/// Told of a server, the project and the text that says what is missing; none when nothing is.
type Missing = dyn Fn(&ServerDef, &Path, Option<&Lack>) + Send + Sync;
/// Told to the windows of a project when one of its servers did not start.
pub const FAILED: &str = "language/failed";
/// What the user looks for by name and may find nothing of, with what a server offers for it.
const SOUGHT: [(&str, &str); 8] = [
    ("definitionProvider", "definition"),
    ("implementationProvider", "implementation"),
    ("typeDefinitionProvider", "typeDefinition"),
    ("referencesProvider", "references"),
    ("typeHierarchyProvider", "typeHierarchy"),
    ("callHierarchyProvider", "callHierarchy"),
    ("hoverProvider", "hover"),
    ("signatureHelpProvider", "signatureHelp"),
];
/// How often a server that ends on its own is started again.
pub const MAX_FAILURES: usize = 3;
/// How long a server may take to start.
const START_TIMEOUT: Duration = Duration::from_secs(180);
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(10);
const HOVER_TIMEOUT: Duration = Duration::from_secs(5);
const DEFINITION_TIMEOUT: Duration = Duration::from_secs(10);
/// An outline is asked for as soon as a server runs, which may read the project first.
const OUTLINE_TIMEOUT: Duration = Duration::from_secs(30);
/// The hierarchies of types and of calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hierarchy {
    Type,
    Call,
}

impl Hierarchy {
    const fn capability(self) -> &'static str {
        match self {
            Self::Type => "typeHierarchy",
            Self::Call => "callHierarchy",
        }
    }

    const fn server_provider(self) -> &'static str {
        match self {
            Self::Type => "typeHierarchyProvider",
            Self::Call => "callHierarchyProvider",
        }
    }

    const fn prepare_method(self) -> &'static str {
        match self {
            Self::Type => "textDocument/prepareTypeHierarchy",
            Self::Call => "textDocument/prepareCallHierarchy",
        }
    }

    /// The server's method for what is in `direction` of an item; `None` for a direction the
    /// hierarchy has not.
    fn children_method(self, direction: &str) -> Option<&'static str> {
        match (self, direction) {
            (Self::Type, "supertypes") => Some("typeHierarchy/supertypes"),
            (Self::Type, "subtypes") => Some("typeHierarchy/subtypes"),
            (Self::Call, "incoming") => Some("callHierarchy/incomingCalls"),
            (Self::Call, "outgoing") => Some("callHierarchy/outgoingCalls"),
            _ => None,
        }
    }
}

/// Finding usages reads the whole project.
const REFERENCES_TIMEOUT: Duration = Duration::from_secs(60);

/// The questions answered with places in files.
#[derive(Debug, Clone, Copy)]
enum Places {
    Definition,
    Implementation,
    TypeDefinition,
    /// The usages of a declaration, the declaration among them.
    References,
}

impl Places {
    /// Its name among capabilities, and the method of plugin code that answers it.
    const fn capability(self) -> &'static str {
        match self {
            Self::Definition => "definition",
            Self::Implementation => "implementation",
            Self::TypeDefinition => "typeDefinition",
            Self::References => "references",
        }
    }

    /// The server capability that says a server answers it.
    const fn server_provider(self) -> &'static str {
        match self {
            Self::Definition => "definitionProvider",
            Self::Implementation => "implementationProvider",
            Self::TypeDefinition => "typeDefinitionProvider",
            Self::References => "referencesProvider",
        }
    }

    const fn server_method(self) -> &'static str {
        match self {
            Self::Definition => "textDocument/definition",
            Self::Implementation => "textDocument/implementation",
            Self::TypeDefinition => "textDocument/typeDefinition",
            Self::References => "textDocument/references",
        }
    }

    const fn timeout(self) -> Duration {
        match self {
            Self::References => REFERENCES_TIMEOUT,
            _ => DEFINITION_TIMEOUT,
        }
    }
}
/// A server capability no server has: what only plugins' services answer is routed past
/// the servers with it.
const NO_SERVER: &str = "x-devforge-none";
/// How long a plugin's command waits for its server to start, preparing it included.
const EXECUTE_START_TIMEOUT: Duration = Duration::from_secs(600);
/// How long nothing may change before a server is asked for problems.
const PROBLEMS_PAUSE: Duration = Duration::from_millis(250);
/// How long a server may take to tell the problems of one file.
const PROBLEMS_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a plugin's command may run.
const EXECUTE_TIMEOUT: Duration = Duration::from_secs(120);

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
    /// That of the files with some endings, where it is another one: `.tsx` is
    /// `typescriptreact`.
    pub language_ids: BTreeMap<String, String>,
    pub extensions: Vec<String>,
    pub filenames: Vec<String>,
    pub launch: Launch,
    pub initialization_options: Value,
    /// Its plugin's name, a key of the plugin's messages.
    pub plugin_name: String,
    /// Notifications of the server that are lines of its log.
    pub logs: Vec<String>,
    /// The endings its library files are shown with: a compiled class as source, by its ending.
    pub shown_as: BTreeMap<String, String>,
}

impl ServerDef {
    /// `path` of a library's file under the ending it is shown with.
    fn shown(&self, path: PathBuf) -> PathBuf {
        let text = path.display().to_string();
        let Some(uri) = opaque_uri(&text) else {
            return path;
        };
        let place = text.rfind('/').map_or(0, |at| at + 1);
        let name = uri.rsplit('/').next().unwrap_or_default();
        let shown = self.shown_as.iter().find_map(|(from, to)| {
            let stem = name.strip_suffix(from.as_str())?;
            Some(PathBuf::from(format!("{}{stem}{to}", &text[..place])))
        });
        shown.unwrap_or(path)
    }

    /// Its name among providers of capabilities: `<plugin>/<id>`.
    pub fn provider(&self) -> String {
        format!("{}/{}", self.plugin, self.id)
    }

    /// Whether the server takes the file at `path`: by its whole name or its ending, ignoring
    /// case.
    pub fn takes(&self, path: &Path) -> bool {
        let path = &*devforge_base::path::treated(path);
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
            return false;
        };
        self.filenames.iter().any(|f| file_name_is(f, &name))
            || self.extensions.iter().any(|e| {
                let e = e.to_lowercase();
                name.ends_with(&e) && name.len() > e.len()
            })
    }

    /// The protocol's language id of the file called `name`.
    fn language_id_of(&self, name: &str) -> &str {
        let name = name.to_lowercase();
        self.language_ids
            .iter()
            .find(|(ending, _)| name.ends_with(&ending.to_lowercase()))
            .map_or(&self.language_id, |(_, id)| id)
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
    language_ids: BTreeMap<String, String>,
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
    #[serde(default)]
    logs: Vec<String>,
    #[serde(default)]
    shown_as: BTreeMap<String, String>,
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
        language_ids: parsed.language_ids,
        extensions: parsed.extensions,
        filenames: parsed.filenames,
        launch,
        initialization_options: parsed.initialization_options,
        plugin_name: manifest.plugin.name.clone(),
        logs: parsed.logs,
        shown_as: parsed.shown_as,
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
    /// Wakes the thread that asks for problems (see [`LanguageServers::ask_for_problems`]);
    /// none for a server that publishes them by itself.
    asker: Option<Sender<()>>,
    /// Set when the IDE stops it, so its end is not a failure.
    /// Whether the documents that waited for it are still being told to it.
    opening: AtomicBool,
    stopping: AtomicBool,
}

impl Running {
    fn open(&self, snapshot: &DocumentSnapshot) {
        let Some(uri) = server_uri(&snapshot.path) else {
            return;
        };
        let mut documents = lock(&self.documents);
        if documents.contains_key(&snapshot.id) {
            return;
        }
        let document = SyncedDocument::new(
            uri,
            self.def
                .language_id_of(
                    &devforge_base::path::treated(Path::new(
                        snapshot.path.file_name().unwrap_or_default(),
                    ))
                    .to_string_lossy(),
                )
                .to_string(),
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
        drop(documents);
        self.ask_problems();
    }

    /// Has the server asked for the problems of its documents, if it is one that tells them
    /// only then.
    fn ask_problems(&self) {
        if let Some(asker) = &self.asker {
            let _ = asker.send(());
        }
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

/// What answers a capability for a document: a server, with the document as that server
/// knows it, or a plugin's code, with the document as it is sent.
#[derive(Clone)]
enum Answerer {
    Server(Arc<Running>, SyncedDocument),
    Code(Arc<ServiceDef>, ServedDocument),
}

impl Answerer {
    fn language(&self) -> &str {
        match self {
            Self::Server(running, _) => &running.def.language_id,
            Self::Code(def, _) => &def.language,
        }
    }

    /// Whether it is a service that adds to the others (see [`ServiceDef::adds`]).
    fn adds(&self) -> bool {
        matches!(self, Self::Code(def, _) if def.adds)
    }

    fn text(&self) -> &str {
        match self {
            Self::Server(_, document) => document.text(),
            Self::Code(_, document) => &document.text,
        }
    }
}

/// A provider's name and what answers for it.
type Routed = (String, Answerer);
/// What is asked of each routed provider.
type Question<T> = dyn Fn(&Answerer) -> Result<T> + Send + Sync;

/// The plugin serving a scheme.
type SchemeOwner = dyn Fn(&str) -> Option<PluginId> + Send + Sync;

/// How servers name the document at `path`: its `file:` URI, or for a file a plugin serves the
/// URI the server named it with (see [`location_path`]); none for other documents.
fn server_uri(path: &VfsPath) -> Option<String> {
    match path.to_local() {
        Some(local) => Some(file_uri(&local)),
        None => opaque_uri(&path.to_string()),
    }
}

/// The schemes of files `running` gives the text of.
fn content_schemes(running: &Running) -> impl Iterator<Item = &str> {
    let schemes = &running.server.capabilities()["workspace"]["textDocumentContent"]["schemes"];
    let schemes = schemes.as_array().map(Vec::as_slice).unwrap_or_default();
    schemes.iter().filter_map(Value::as_str)
}

pub struct LanguageServers {
    defs: RwLock<Vec<ServerDef>>,
    /// The plugins' language services (see [`crate::language_services`]).
    services: RwLock<Vec<Arc<ServiceDef>>>,
    /// Which texts of other languages files hold; set once.
    structures: OnceLock<Weak<Structures>>,
    state: Mutex<State>,
    documents: Arc<Documents>,
    decorations: Arc<Decorations>,
    shell: Arc<dyn Shell>,
    caller: OnceLock<Box<Caller>>,
    listeners: Listeners,
    /// Which server answers what, by language.
    routes: Routes,
    /// The user's routes and shadowing.
    settings: OnceLock<Arc<SettingsService>>,
    /// The windows told when a server of their project does not start.
    windows: OnceLock<Arc<crate::sessions::Windows>>,
    /// Tells the windows of a project that a server of it is missing, or no longer; set once.
    missing: OnceLock<Box<Missing>>,
    /// Where shadow mode keeps what both providers answered; set once.
    shadow_log: OnceLock<Arc<devforge_shadow::Log>>,
    /// The plugin serving a scheme, whose servers take its files; set once.
    scheme_owner: OnceLock<Box<SchemeOwner>>,
    /// The languages plugins declare; set once.
    declared: OnceLock<Arc<crate::languages::Languages>>,
    /// What the servers are busy with.
    works: Arc<ServerWorks>,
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
            "$/progress" => {
                let name = servers.called(&self.key);
                servers.works.progress(&self.key, &name, &params);
            }
            _ if servers.logs_with(&self.key, method) => {
                servers.works.message(&self.key, &params);
            }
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
            servers.works.gone(&self.key);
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
            services: RwLock::default(),
            structures: OnceLock::new(),
            state: Mutex::default(),
            documents,
            decorations,
            shell,
            caller: OnceLock::new(),
            listeners: Listeners::default(),
            routes: Routes::default(),
            settings: OnceLock::new(),
            windows: OnceLock::new(),
            missing: OnceLock::new(),
            shadow_log: OnceLock::new(),
            scheme_owner: OnceLock::new(),
            declared: OnceLock::new(),
            works: Arc::default(),
            this: this.clone(),
        })
    }

    /// Where what servers are busy with is shown; set once.
    pub fn set_tasks(&self, tasks: Weak<crate::tasks::Tasks>) {
        self.works.set_tasks(tasks);
        let this = self.this.clone();
        self.works.set_changed(move |key| {
            let Some(this) = this.upgrade() else { return };
            let running = this.running_of(key);
            let ids: Vec<DocumentId> = running
                .map(|running| lock(&running.documents).keys().copied().collect())
                .unwrap_or_default();
            for id in ids {
                this.listeners.notify(CHANGED, json!({ "id": id }));
            }
        });
    }

    fn running_of(&self, key: &Key) -> Option<Arc<Running>> {
        match lock(&self.state).servers.get(key) {
            Some(Slot::Ready(running)) => Some(Arc::clone(running)),
            _ => None,
        }
    }

    /// What users call the server `key`: the language of its files, else its id.
    fn called(&self, key: &Key) -> String {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        let def = defs.iter().find(|d| d.plugin == key.1 && d.id == key.2);
        let language = def.map_or(key.2.as_str(), |def| def.language_id.as_str());
        self.declared
            .get()
            .and_then(|declared| declared.product(language))
            .unwrap_or_else(|| language.to_string())
    }

    /// Whether the server `key` tells its log with `method`.
    fn logs_with(&self, key: &Key, method: &str) -> bool {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner());
        let def = defs.iter().find(|d| d.plugin == key.1 && d.id == key.2);
        match def {
            Some(def) if !def.logs.is_empty() => def.logs.iter().any(|own| own == method),
            _ => method == "window/logMessage",
        }
    }

    /// The text of the file at `uri` from a running server that gives those of its scheme.
    pub fn file_text(&self, uri: &str) -> Option<String> {
        let (scheme, _) = uri.split_once(':')?;
        self.running()
            .into_iter()
            .filter(|running| content_schemes(running).any(|own| own == scheme))
            .find_map(|running| {
                let asked = running.server.request(
                    "workspace/textDocumentContent",
                    json!({ "uri": uri }),
                    CONTENT_TIMEOUT,
                );
                let answer = asked.inspect_err(
                    |error| tracing::warn!(uri, %error, "a library's file was not given"),
                );
                answer.ok()?["text"].as_str().map(str::to_string)
            })
    }

    /// Reads the files of the schemes `running` gives, unless something else does.
    fn serve_files(&self, running: &Running) {
        let vfs = self.documents.vfs();
        let own = content_schemes(running).filter_map(|scheme| {
            let path = location_path(&format!("{scheme}://x"))?;
            VfsPath::parse(&path).ok()
        });
        for path in own {
            if vfs.provider(&path).is_err() {
                let scheme = path.scheme().as_str();
                vfs.register(Arc::new(ServerFiles::new(scheme, self.this.clone(), vfs)));
            }
        }
    }

    /// Which files write full names is up to the declared `languages`; set once.
    pub fn set_languages(&self, languages: Arc<crate::languages::Languages>) {
        let _ = self.declared.set(languages);
    }

    /// Which plugin serves a scheme, so that its servers take the files it serves; set once.
    pub fn set_scheme_owner(
        &self,
        owner: impl Fn(&str) -> Option<PluginId> + Send + Sync + 'static,
    ) {
        let _ = self.scheme_owner.set(Box::new(owner));
    }

    /// Where the windows are told of servers that do not start; set once.
    pub fn set_windows(&self, windows: Arc<crate::sessions::Windows>) {
        let _ = self.windows.set(windows);
    }

    /// Who tells the user of servers that have to be installed; set once.
    pub fn set_missing(
        &self,
        missing: impl Fn(&ServerDef, &Path, Option<&Lack>) + Send + Sync + 'static,
    ) {
        let _ = self.missing.set(Box::new(missing));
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
    /// Where the user's routes and shadowing are read; set once.
    pub fn set_settings(&self, settings: Arc<SettingsService>) {
        let _ = self.settings.set(settings);
    }

    /// Where shadow mode keeps its records (`cargo xtask shadow-report` reads them); set once.
    /// Without one, differences are only logged.
    pub fn set_shadow_log(&self, log: Arc<devforge_shadow::Log>) {
        let _ = self.shadow_log.set(log);
    }

    /// A language service a plugin declares.
    pub fn add_service(&self, def: ServiceDef) {
        self.services
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(Arc::new(def));
    }

    /// A default route a plugin declares.
    pub fn add_route(&self, def: RouteDef) {
        self.routes.add(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.routes.remove_plugin(plugin);
        self.services
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.plugin != plugin);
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

    /// Whether a server for the file at `path` of the project at `root` is still starting, or
    /// has yet to be told of the files that waited for it.
    pub fn starting(&self, root: &Path, path: &Path) -> bool {
        let defs = self.defs_for(path);
        let state = lock(&self.state);
        defs.into_iter().any(|def| {
            let key = (root.to_path_buf(), def.plugin, def.id);
            match state.servers.get(&key) {
                Some(Slot::Starting(_)) => true,
                Some(Slot::Ready(running)) => running.opening.load(Ordering::SeqCst),
                None => false,
            }
        })
    }

    /// Whether a server knows document `id`.
    pub fn serves(&self, id: DocumentId) -> bool {
        self.running()
            .iter()
            .any(|running| lock(&running.documents).contains_key(&id))
    }

    /// Window `window` opened `snapshot`: its servers learn of it, started first if need be.
    pub fn opened(&self, window: &str, snapshot: &DocumentSnapshot) {
        let Some(root) = self.shell.project_of(window) else {
            return;
        };
        let defs = match snapshot.path.to_local() {
            Some(path) => self.defs_for(&path),
            // A file a plugin serves (a library's class): the servers of that plugin, which
            // know it by the URI they named it with.
            None => {
                let owner = self
                    .scheme_owner
                    .get()
                    .and_then(|owner| owner(snapshot.path.scheme().as_str()));
                let (Some(owner), Some(name), Some(_)) =
                    (owner, snapshot.path.file_name(), server_uri(&snapshot.path))
                else {
                    return;
                };
                self.defs_for(Path::new(name))
                    .into_iter()
                    .filter(|def| def.plugin == owner)
                    .collect()
            }
        };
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
    fn command(&self, def: &ServerDef, root: &Path) -> Result<Start> {
        match &def.launch {
            Launch::Program { program, args } => Ok(Start::Now(Launched {
                command: ServerCommand {
                    program: program.clone(),
                    args: args.clone(),
                    env: Vec::new(),
                    cwd: root.to_path_buf(),
                },
                folders: Vec::new(),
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
        let start = self.command(&def, &key.0);
        if let Some(tell) = self.missing.get() {
            let text = match &start {
                Ok(Start::Missing(lack)) => Some(lack),
                _ => None,
            };
            tell(&def, &key.0, text);
        }
        let launched = match start {
            Ok(Start::Now(launched)) => Ok(launched),
            // The plugin starts it when it can.
            Ok(Start::Later | Start::Missing(_)) => {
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
                folders: launched.folders,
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
                let windows: Vec<String> = {
                    let mut state = lock(&self.state);
                    state.servers.remove(&key);
                    *state.failures.entry(key.clone()).or_default() += 1;
                    state
                        .windows
                        .iter()
                        .filter(|(_, root)| **root == key.0)
                        .map(|(window, _)| window.clone())
                        .collect()
                };
                if let Some(all) = self.windows.get() {
                    let told = json!({
                        "plugin": def.plugin.as_str(),
                        "server": def.id,
                        "name": def.plugin_name,
                        "error": error,
                    });
                    for window in windows {
                        all.notify(&window, FAILED, told.clone());
                    }
                }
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
        let pulls = !server.capabilities()["diagnosticProvider"].is_null();
        let (asker, asked) = std::sync::mpsc::channel();
        let running = Arc::new(Running {
            asker: pulls.then_some(asker),
            kind: sync_kind(server.capabilities()),
            def,
            server,
            documents: Mutex::default(),
            opening: AtomicBool::new(true),
            stopping: AtomicBool::new(false),
        });
        self.serve_files(&running);
        if pulls {
            self.ask_for_problems(key.clone(), Arc::downgrade(&running), asked);
        }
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
        running.opening.store(false, Ordering::SeqCst);
    }

    /// Asks the server `running` of `key` for the problems of its documents each time `asked`
    /// wakes it and nothing has changed for a moment, on a thread of its own that ends with
    /// the server. All of them: a change in one file makes and mends problems in others.
    fn ask_for_problems(&self, key: Key, running: Weak<Running>, asked: Receiver<()>) {
        let this = self.this.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("lsp-problems {}", key.2))
            .spawn(move || {
                while asked.recv().is_ok() {
                    while asked.recv_timeout(PROBLEMS_PAUSE).is_ok() {}
                    let (Some(this), Some(running)) = (this.upgrade(), running.upgrade()) else {
                        return;
                    };
                    this.pull_problems(&key, &running);
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "problems of a language server are not asked for");
        }
    }

    fn pull_problems(&self, key: &Key, running: &Running) {
        let documents: Vec<(String, i64)> = lock(&running.documents)
            .values()
            .map(|d| (d.uri().to_string(), d.version()))
            .collect();
        for (uri, version) in documents {
            if running.stopping.load(Ordering::SeqCst) {
                return;
            }
            let answer = running.server.request(
                "textDocument/diagnostic",
                json!({ "textDocument": { "uri": uri } }),
                PROBLEMS_TIMEOUT,
            );
            match answer {
                // Without earlier results named, an answer is always the whole list.
                Ok(report) if report["items"].is_array() => self.diagnostics(
                    key,
                    &json!({ "uri": uri, "version": version, "diagnostics": report["items"] }),
                ),
                Ok(_) => {}
                Err(error) => {
                    tracing::debug!(%error, "a language server did not tell a file's problems");
                }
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
            drop(documents);
            running.ask_problems();
        }
    }

    /// The file at `path` was saved: the servers that want to hear it do.
    pub fn saved(&self, path: &Path) {
        let uri = file_uri(path);
        for running in self.running() {
            running.ask_problems();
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
        // Problems come from the first running server their route names, among this
        // project's servers of the language; the others' are not shown.
        let others: Vec<Arc<Running>> = self
            .running()
            .into_iter()
            .filter(|r| {
                r.server.root() == running.server.root()
                    && r.def.language_id == running.def.language_id
            })
            .collect();
        if !self.first_for_problems(&others, &running) {
            self.decorations.clear(id, &running.def.layer());
            return;
        }
        for other in &others {
            if !Arc::ptr_eq(other, &running) {
                self.decorations.clear(id, &other.def.layer());
            }
        }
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

    /// The servers of document `id` that offer `provider` (`completionProvider`…), with the
    /// document as each knows it, in the order `capability` is routed for its language. All
    /// know it at `version_asked`, or the answer is `language.outdated`.
    fn routed(
        &self,
        id: DocumentId,
        version_asked: Option<u64>,
        provider: Option<&str>,
        capability: &str,
    ) -> Result<Vec<Routed>> {
        let mut candidates = Vec::new();
        for running in self.running() {
            if provider.is_some_and(|p| !running.offers(p)) {
                continue;
            }
            let document = lock(&running.documents).get(&id).cloned();
            let Some(document) = document else {
                continue;
            };
            if let Some(asked) = version_asked
                && document.version() != version(asked)
            {
                return Err(Error::new("language.outdated")
                    .with("version", asked)
                    .with("known", document.version()));
            }
            candidates.push((running.def.provider(), running, document));
        }
        // Declared order first, so ties keep it.
        candidates.sort_by_key(|(_, running, _)| self.declared_at(&running.def));
        let mut candidates: Vec<Routed> = candidates
            .into_iter()
            .map(|(provider, running, document)| (provider, Answerer::Server(running, document)))
            .collect();
        // The plugins' services after the servers, unless a route says otherwise.
        candidates.extend(self.served(id, version_asked, capability)?);
        let Some(language) = candidates
            .first()
            .map(|(_, answerer)| answerer.language().to_string())
        else {
            return Ok(candidates);
        };
        let routes = self
            .settings
            .get()
            .and_then(|settings| settings.settings().get(capability_routes::ROUTES));
        let chosen = capability_routes::choice(routes.as_ref(), &language, capability);
        let defaults = self.routes.defaults(&language, capability);
        let mut routed = capability_routes::order(candidates, &defaults, chosen.as_deref());
        routed.sort_by_key(|(_, answerer)| !answerer.adds());
        Ok(routed)
    }

    /// The plugins' services that answer `capability` for document `id`, with the document as
    /// they are sent it; none for a document that is not a local file or is too large.
    fn served(
        &self,
        id: DocumentId,
        version_asked: Option<u64>,
        capability: &str,
    ) -> Result<Vec<Routed>> {
        let services: Vec<Arc<ServiceDef>> = self
            .services
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|def| def.answers(capability))
            .cloned()
            .collect();
        if services.is_empty() {
            return Ok(Vec::new());
        }
        let Ok(info) = self.documents.get(id) else {
            return Ok(Vec::new());
        };
        let path = PathBuf::from(&info.path);
        if !path.is_absolute() || info.text.len() > language_services::MAX_BYTES {
            return Ok(Vec::new());
        }
        let services: Vec<Arc<ServiceDef>> = services
            .into_iter()
            .filter(|def| def.takes(&path))
            .collect();
        if services.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(asked) = version_asked
            && info.version != asked
        {
            return Err(Error::new("language.outdated")
                .with("version", asked)
                .with("known", info.version));
        }
        let document = ServedDocument {
            path,
            version: info.version,
            text: info.text,
            host: None,
        };
        Ok(services
            .into_iter()
            .map(|def| (def.provider(), Answerer::Code(def, document.clone())))
            .collect())
    }

    /// Where the texts of other languages in files are known from; set once.
    pub fn set_structures(&self, structures: Weak<Structures>) {
        let _ = self.structures.set(structures);
    }

    /// The services that answer for text of their language injected in the file at `path`.
    fn injected_services(&self, path: &Path) -> Vec<Arc<ServiceDef>> {
        let mut services: Vec<Arc<ServiceDef>> = self
            .services
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|def| def.injected)
            .cloned()
            .collect();
        if services.is_empty() {
            return services;
        }
        let languages = self
            .structures
            .get()
            .and_then(Weak::upgrade)
            .map(|structures| structures.injected_languages(path))
            .unwrap_or_default();
        services.retain(|def| languages.contains(&def.language));
        services
    }

    /// The services that answer `capability` at the UTF-16 `offset` of document `id` because
    /// text of their language is injected there; asked before the file's own providers.
    fn injected(&self, id: DocumentId, offset: usize, capability: &str) -> Vec<Routed> {
        let Ok(info) = self.documents.get(id) else {
            return Vec::new();
        };
        let path = PathBuf::from(&info.path);
        if !path.is_absolute() || info.text.len() > language_services::MAX_BYTES {
            return Vec::new();
        }
        let mut services = self.injected_services(&path);
        services.retain(|def| def.answers(capability));
        if services.is_empty() {
            return Vec::new();
        }
        let Some(structures) = self.structures.get().and_then(Weak::upgrade) else {
            return Vec::new();
        };
        let texts = match structures.injected(&path, info.version, &info.text) {
            Ok(texts) => texts,
            Err(error) => {
                tracing::debug!(%error, "injected text could not be read");
                return Vec::new();
            }
        };
        let at = language_services::byte_offset(&info.text, offset);
        let Some(text) = u32::try_from(at)
            .ok()
            .and_then(|at| texts.iter().find(|t| t.fragment.inside(at).is_some()))
        else {
            return Vec::new();
        };
        let document = ServedDocument {
            path: PathBuf::from(&text.path),
            version: info.version,
            text: text.fragment.text.clone(),
            host: Some(Arc::new(language_services::Host {
                document: ServedDocument {
                    path,
                    version: info.version,
                    text: info.text,
                    host: None,
                },
                fragment: text.fragment.clone(),
            })),
        };
        services
            .into_iter()
            .filter(|def| def.language == text.language)
            .map(|def| (def.provider(), Answerer::Code(def, document.clone())))
            .collect()
    }

    /// Whether `running` is the first of `servers` that problems are routed to: before them,
    /// a plugin service may give them (see [`Self::problems_from`]).
    fn first_for_problems(&self, servers: &[Arc<Running>], running: &Arc<Running>) -> bool {
        let mut candidates: Vec<(String, Option<&Arc<Running>>)> = servers
            .iter()
            .map(|r| (r.def.provider(), Some(r)))
            .collect();
        candidates.sort_by_key(|(_, r)| r.map_or(usize::MAX, |r| self.declared_at(&r.def)));
        let language = &running.def.language_id;
        candidates.extend(
            self.problem_services(language, None)
                .into_iter()
                .map(|def| (def.provider(), None)),
        );
        self.problems_order(language, candidates)
            .first()
            .is_some_and(|(_, first)| first.is_some_and(|first| Arc::ptr_eq(first, running)))
    }

    /// Whether the problems shown for the file at `path` are those `plugin`'s language service
    /// gives: it answers `diagnostics` for the file and comes before the language servers
    /// declared for it.
    pub fn problems_from(&self, plugin: &PluginId, path: &Path) -> bool {
        let Some(own) = self
            .problem_services("", Some(path))
            .into_iter()
            .find(|def| &def.plugin == plugin)
        else {
            return false;
        };
        let language = own.language.clone();
        let mut candidates: Vec<(String, bool)> = self
            .defs_for(path)
            .into_iter()
            .filter(|def| def.language_id == language)
            .map(|def| (def.provider(), false))
            .collect();
        candidates.extend(
            self.problem_services(&language, Some(path))
                .into_iter()
                .map(|def| {
                    let mine = def.plugin == *plugin;
                    (def.provider(), mine)
                }),
        );
        self.problems_order(&language, candidates)
            .first()
            .is_some_and(|(_, mine)| *mine)
    }

    /// The plugin services that give problems: for `language` (any, when empty), and the file
    /// at `path` when given.
    fn problem_services(&self, language: &str, path: Option<&Path>) -> Vec<Arc<ServiceDef>> {
        self.services
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|def| def.answers("diagnostics"))
            .filter(|def| language.is_empty() || def.language == language)
            .filter(|def| path.is_none_or(|path| def.takes(path)))
            .cloned()
            .collect()
    }

    /// `candidates` in the order problems of `language` are routed.
    fn problems_order<T>(&self, language: &str, candidates: Vec<(String, T)>) -> Vec<(String, T)> {
        let routes = self
            .settings
            .get()
            .and_then(|settings| settings.settings().get(capability_routes::ROUTES));
        let chosen = capability_routes::choice(routes.as_ref(), language, "diagnostics");
        let defaults = self.routes.defaults(language, "diagnostics");
        capability_routes::order(candidates, &defaults, chosen.as_deref())
    }

    /// Where `def` stands among the declared servers.
    fn declared_at(&self, def: &ServerDef) -> usize {
        self.defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .position(|d| d.plugin == def.plugin && d.id == def.id)
            .unwrap_or(usize::MAX)
    }

    fn shadowing(&self) -> bool {
        self.settings
            .get()
            .and_then(|settings| settings.settings().get(capability_routes::SHADOW))
            .is_some_and(|value| value == Value::Bool(true))
    }

    /// Asks the routed servers in turn: the first answer that is not empty is the answer; a
    /// failure or an empty answer hands over to the next. With shadowing on, the next one is
    /// asked too, in the background, and both answers are kept in the shadow log.
    fn ask<T: Send + 'static>(
        &self,
        routed: Vec<Routed>,
        capability: &'static str,
        question: Arc<Question<T>>,
        empty: fn(&T) -> bool,
        summary: fn(&T) -> Value,
    ) -> Result<Option<T>> {
        let mut failure = None;
        let mut nothing = None;
        let mut rest = routed.into_iter();
        while let Some((provider, answerer)) = rest.next() {
            match question(&answerer) {
                Ok(answer) if !empty(&answer) => {
                    if self.shadowing()
                        && let Some((other, shadow)) = rest.next()
                    {
                        let used = summary(&answer);
                        let question = Arc::clone(&question);
                        let log = self.shadow_log.get().cloned();
                        let _ = std::thread::Builder::new().name("lsp-shadow".into()).spawn(
                            move || {
                                let theirs = question(&shadow)
                                    .map(|answer| summary(&answer))
                                    .unwrap_or_else(|error| json!({ "error": error.code() }));
                                let record = devforge_shadow::Record {
                                    at: std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map_or(0, |since| {
                                            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
                                        }),
                                    capability: capability.to_string(),
                                    language: shadow.language().to_string(),
                                    category: devforge_shadow::category(&used, &theirs),
                                    file: devforge_shadow::fingerprint(shadow.text()),
                                    used: provider,
                                    other,
                                    used_answer: used,
                                    other_answer: theirs,
                                };
                                tracing::debug!(
                                    target: "devforge::shadow",
                                    capability,
                                    used = record.used,
                                    other = record.other,
                                    category = record.category,
                                    "capability shadow"
                                );
                                if let Some(log) = log
                                    && let Err(error) = log.write(&record)
                                {
                                    tracing::warn!(%error, "a shadow record was not kept");
                                }
                            },
                        );
                    }
                    return Ok(Some(answer));
                }
                Ok(answer) => {
                    nothing.get_or_insert(answer);
                }
                Err(error) => {
                    tracing::debug!(provider, %error, capability, "a provider failed; trying the next");
                    failure.get_or_insert(error);
                }
            }
        }
        match (nothing, failure) {
            (Some(answer), _) => Ok(Some(answer)),
            (None, Some(error)) => Err(error),
            (None, None) => Ok(None),
        }
    }

    /// The servers meant for document `id` that do not run: `{plugin, name, state, without}`, where the
    /// state is `waiting` (the plugin has no program for it, or not yet), `starting` or `failed`;
    /// and those that run but still read the project (`loading`) or could not (`partial`).
    /// `without` are the [`SOUGHT`] nothing else answers: what only adds to a server's answers
    /// knows a few names of its own, not the language.
    fn absent(&self, id: DocumentId) -> Vec<Value> {
        let Ok(info) = self.documents.get(id) else {
            return Vec::new();
        };
        let path = Path::new(&info.path);
        let without: Vec<&str> = SOUGHT
            .into_iter()
            .filter(|(provider, capability)| {
                let routed = self.routed(id, None, Some(provider), capability);
                routed.is_ok_and(|all| all.iter().all(|(_, answerer)| answerer.adds()))
            })
            .map(|(_, capability)| capability)
            .collect();
        let state = lock(&self.state);
        let mut absent = Vec::new();
        for def in self.defs_for(path) {
            let own =
                |key: &Key| path.starts_with(&key.0) && key.1 == def.plugin && key.2 == def.id;
            let slot = state.servers.iter().find(|(key, _)| own(key));
            let is = match slot {
                // It runs, but does not know all of the project yet.
                Some((key, Slot::Ready(_))) if self.works.busy(key) || self.works.failed(key) => {
                    let state = if self.works.busy(key) {
                        "loading"
                    } else {
                        "partial"
                    };
                    absent.push(json!({
                        "plugin": def.plugin.as_str(), "name": def.plugin_name, "state": state,
                        "without": SOUGHT.map(|(_, capability)| capability)
                    }));
                    continue;
                }
                Some((_, Slot::Ready(_))) => continue,
                Some((key, Slot::Starting(_))) if state.parked.contains(key) => "waiting",
                Some((_, Slot::Starting(_))) => "starting",
                None if state.failures.keys().any(own) => "failed",
                None => continue,
            };
            absent.push(json!({
                "plugin": def.plugin.as_str(), "name": def.plugin_name, "state": is,
                "without": without
            }));
        }
        absent
    }

    /// What the servers of document `id` can do, as routed: `{servers, absent, completion, hover,
    /// definition, triggerCharacters}`.
    pub fn info(&self, id: DocumentId) -> Value {
        let routed = |provider: &str, capability: &str| {
            self.routed(id, None, Some(provider), capability)
                .unwrap_or_default()
        };
        let servers: Vec<String> = self
            .routed(id, None, None, "completion")
            .unwrap_or_default()
            .iter()
            .map(|(provider, _)| provider.clone())
            .collect();
        let completion = routed("completionProvider", "completion");
        // Text of other languages in the file has services of its own.
        let injected = self
            .documents
            .get(id)
            .map(|info| self.injected_services(Path::new(&info.path)))
            .unwrap_or_default();
        let inside = |capability: &str| injected.iter().any(|def| def.answers(capability));
        let mut triggers: Vec<String> = Vec::new();
        for (_, answerer) in &completion {
            let characters = match answerer {
                Answerer::Server(running, _) => {
                    features::trigger_characters(running.server.capabilities())
                }
                Answerer::Code(def, _) => def.triggers.clone(),
            };
            for character in characters {
                if !triggers.contains(&character) {
                    triggers.push(character);
                }
            }
        }
        for def in injected.iter().filter(|def| def.answers("completion")) {
            for character in &def.triggers {
                if !triggers.contains(character) {
                    triggers.push(character.clone());
                }
            }
        }
        let signatures = routed("signatureHelpProvider", "signatureHelp");
        let mut signature_triggers: Vec<String> = Vec::new();
        for (_, answerer) in &signatures {
            let characters = match answerer {
                Answerer::Server(running, _) => {
                    features::signature_triggers(running.server.capabilities())
                }
                Answerer::Code(def, _) => def.signature_triggers.clone(),
            };
            for character in characters {
                if !signature_triggers.contains(&character) {
                    signature_triggers.push(character);
                }
            }
        }
        json!({
            "servers": servers,
            "absent": self.absent(id),
            "completion": !completion.is_empty() || inside("completion"),
            "hover": !routed("hoverProvider", "hover").is_empty() || inside("hover"),
            "definition": !routed("definitionProvider", "definition").is_empty()
                || inside("definition"),
            "implementation": !routed("implementationProvider", "implementation").is_empty(),
            "typeDefinition": !routed("typeDefinitionProvider", "typeDefinition").is_empty(),
            "references": !routed("referencesProvider", "references").is_empty(),
            "typeHierarchy": !routed("typeHierarchyProvider", "typeHierarchy").is_empty(),
            "callHierarchy": !routed("callHierarchyProvider", "callHierarchy").is_empty(),
            "rename": !routed("renameProvider", "rename").is_empty(),
            "move": !routed(NO_SERVER, "move").is_empty(),
            "extract": !routed(NO_SERVER, "extract").is_empty(),
            "inline": !routed(NO_SERVER, "inline").is_empty(),
            "changeSignature": !routed(NO_SERVER, "changeSignature").is_empty(),
            "safeDelete": !routed(NO_SERVER, "safeDelete").is_empty(),
            "moveMembers": !routed(NO_SERVER, "moveMembers").is_empty(),
            "quickFix": !routed(NO_SERVER, "quickFix").is_empty(),
            "signatureHelp": !signatures.is_empty(),
            "signatureTriggers": signature_triggers,
            "inlayHints": !routed("inlayHintProvider", "inlayHints").is_empty(),
            "outline": !routed("documentSymbolProvider", "outline").is_empty(),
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
        let mut routed =
            self.routed(id, Some(version), Some("completionProvider"), "completion")?;
        routed.splice(0..0, self.injected(id, offset, "completion"));
        let (adding, routed): (Vec<Routed>, Vec<Routed>) = routed
            .into_iter()
            .partition(|(_, answerer)| answerer.adds());
        let trigger = trigger.map(str::to_string);
        let this = self.this.clone();
        let question: Arc<Question<Completions>> =
            Arc::new(move |answerer: &Answerer| match answerer {
                Answerer::Server(running, document) => {
                    // A character only some servers take does not ask the others.
                    if let Some(character) = &trigger
                        && !features::trigger_characters(running.server.capabilities())
                            .contains(character)
                    {
                        return Ok(Completions {
                            items: Vec::new(),
                            incomplete: false,
                        });
                    }
                    let params = features::completion_params(document, offset, trigger.as_deref());
                    let answer = running.server.request(
                        "textDocument/completion",
                        params,
                        COMPLETION_TIMEOUT,
                    )?;
                    Ok(features::completions(document, offset, &answer))
                }
                Answerer::Code(def, document) => {
                    if let Some(character) = &trigger
                        && !def.triggers.contains(character)
                    {
                        return Ok(Completions {
                            items: Vec::new(),
                            incomplete: false,
                        });
                    }
                    let servers = this
                        .upgrade()
                        .ok_or_else(|| Error::new("language.service.unavailable"))?;
                    let caller = servers
                        .caller
                        .get()
                        .ok_or_else(|| Error::new("language.service.unavailable"))?;
                    let answer = caller(
                        &def.plugin,
                        &def.implementation,
                        "completion",
                        &language_services::completion_params(document, offset, trigger.as_deref()),
                    )?;
                    language_services::completions(&def.plugin, document, offset, &answer)
                }
            });
        let mut added = Completions {
            items: Vec::new(),
            incomplete: false,
        };
        for (provider, answerer) in &adding {
            match question(answerer) {
                Ok(more) => {
                    added.incomplete |= more.incomplete;
                    added.items.extend(more.items.into_iter().map(|mut item| {
                        // Above the others', in the service's order.
                        item.sort = format!(" {}", item.sort);
                        item
                    }));
                }
                Err(error) => {
                    tracing::debug!(provider, %error, "a service had no completions to add");
                }
            }
        }
        let found = self.ask(
            routed,
            "completion",
            question,
            |found: &Completions| found.items.is_empty() && !found.incomplete,
            |found: &Completions| {
                let mut labels: Vec<&str> = found.items.iter().map(|i| i.label.as_str()).collect();
                labels.sort_unstable();
                json!({ "count": labels.len(), "labels": labels.into_iter().take(50).collect::<Vec<_>>() })
            },
        );
        let found = match found {
            Err(_) if !added.items.is_empty() => None,
            found => found?,
        };
        if let Some(found) = found {
            added.incomplete |= found.incomplete;
            added.items.extend(found.items);
        }
        Ok(added)
    }

    pub fn hover(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        let mut routed = self.routed(id, Some(version), Some("hoverProvider"), "hover")?;
        routed.splice(0..0, self.injected(id, offset, "hover"));
        let this = self.this.clone();
        let found = self.ask(
            routed,
            "hover",
            Arc::new(move |answerer: &Answerer| match answerer {
                Answerer::Server(running, document) => {
                    let params = features::position_params(document, offset);
                    let answer =
                        running
                            .server
                            .request("textDocument/hover", params, HOVER_TIMEOUT)?;
                    Ok(features::hover(document, &answer))
                }
                Answerer::Code(def, document) => {
                    let servers = this
                        .upgrade()
                        .ok_or_else(|| Error::new("language.service.unavailable"))?;
                    let caller = servers
                        .caller
                        .get()
                        .ok_or_else(|| Error::new("language.service.unavailable"))?;
                    let answer = caller(
                        &def.plugin,
                        &def.implementation,
                        "hover",
                        &language_services::place_params(document, offset),
                    )?;
                    language_services::hover(&def.plugin, document, &answer)
                }
            }),
            |found: &Option<features::Hover>| found.is_none(),
            |found: &Option<features::Hover>| {
                json!(found.as_ref().map(|h| h.markdown.trim().to_string()))
            },
        )?;
        to_value(&found.flatten())
    }

    /// The parameters of the call whose arguments `offset` is in, asked by typing `trigger`
    /// or not: `{signatures, active}` or `null`.
    pub fn signature_help(
        &self,
        id: DocumentId,
        version: u64,
        offset: usize,
        trigger: Option<&str>,
    ) -> Result<Value> {
        let routed = self.routed(
            id,
            Some(version),
            Some("signatureHelpProvider"),
            "signatureHelp",
        )?;
        let trigger = trigger.map(str::to_string);
        let this = self.this.clone();
        let found = self.ask(
            routed,
            "signatureHelp",
            Arc::new(move |answerer: &Answerer| match answerer {
                Answerer::Server(running, document) => {
                    // A character only some servers take does not ask the others.
                    if let Some(character) = &trigger
                        && !features::signature_triggers(running.server.capabilities())
                            .contains(character)
                    {
                        return Ok(None);
                    }
                    let params =
                        features::signature_help_params(document, offset, trigger.as_deref());
                    let answer = running.server.request(
                        "textDocument/signatureHelp",
                        params,
                        HOVER_TIMEOUT,
                    )?;
                    Ok(features::signature_help(&answer))
                }
                Answerer::Code(def, document) => {
                    if let Some(character) = &trigger
                        && !def.signature_triggers.contains(character)
                    {
                        return Ok(None);
                    }
                    let servers = this
                        .upgrade()
                        .ok_or_else(|| Error::new("language.service.unavailable"))?;
                    let caller = servers
                        .caller
                        .get()
                        .ok_or_else(|| Error::new("language.service.unavailable"))?;
                    let answer = caller(
                        &def.plugin,
                        &def.implementation,
                        "signatureHelp",
                        &language_services::completion_params(document, offset, trigger.as_deref()),
                    )?;
                    language_services::signature_help(&def.plugin, &answer)
                }
            }),
            |found: &Option<features::SignatureHelp>| found.is_none(),
            |found: &Option<features::SignatureHelp>| {
                json!(found.as_ref().map(|help| {
                    help.signatures
                        .iter()
                        .map(|s| s.label.clone())
                        .collect::<Vec<_>>()
                }))
            },
        )?;
        to_value(&found.flatten())
    }

    /// What document `id` declares, as its servers say.
    pub fn outline(&self, id: DocumentId, version: u64) -> Result<Vec<features::OutlineItem>> {
        let routed = self.routed(id, Some(version), Some("documentSymbolProvider"), "outline")?;
        let found = self.ask(
            routed,
            "outline",
            Arc::new(|answerer: &Answerer| match answerer {
                Answerer::Server(running, document) => {
                    let answer = running.server.request(
                        "textDocument/documentSymbol",
                        features::outline_params(document),
                        OUTLINE_TIMEOUT,
                    )?;
                    Ok(features::outline(document, &answer))
                }
                // Plugins' code gives outlines with the structure.
                Answerer::Code(..) => Ok(Vec::new()),
            }),
            |found: &Vec<features::OutlineItem>| found.is_empty(),
            |found: &Vec<features::OutlineItem>| {
                json!(found.iter().take(50).map(|i| &i.name).collect::<Vec<_>>())
            },
        )?;
        Ok(found.unwrap_or_default())
    }

    /// The inlay hints of the UTF-16 range `from..to`: `[{offset, label, kind, padLeft,
    /// padRight}]`.
    pub fn inlay_hints(
        &self,
        id: DocumentId,
        version: u64,
        from: usize,
        to: usize,
    ) -> Result<Value> {
        let routed = self.routed(id, Some(version), Some("inlayHintProvider"), "inlayHints")?;
        let this = self.this.clone();
        let found = self.ask(
            routed,
            "inlayHints",
            Arc::new(move |answerer: &Answerer| match answerer {
                Answerer::Server(running, document) => {
                    let params = features::inlay_hint_params(document, from, to);
                    let answer =
                        running
                            .server
                            .request("textDocument/inlayHint", params, HOVER_TIMEOUT)?;
                    Ok(features::inlay_hints(document, &answer))
                }
                Answerer::Code(def, document) => {
                    let servers = this
                        .upgrade()
                        .ok_or_else(|| Error::new("language.service.unavailable"))?;
                    let caller = servers
                        .caller
                        .get()
                        .ok_or_else(|| Error::new("language.service.unavailable"))?;
                    let answer = caller(
                        &def.plugin,
                        &def.implementation,
                        "inlayHints",
                        &language_services::inlay_hint_params(document, from, to),
                    )?;
                    language_services::inlay_hints(&def.plugin, document, &answer)
                }
            }),
            |found: &Vec<features::InlayHint>| found.is_empty(),
            |found: &Vec<features::InlayHint>| {
                json!(
                    found
                        .iter()
                        .map(|h| h.label.clone())
                        .take(50)
                        .collect::<Vec<_>>()
                )
            },
        )?;
        to_value(&found.unwrap_or_default())
    }

    pub fn definition(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        self.places(Places::Definition, id, version, offset)
    }

    pub fn implementation(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        self.places(Places::Implementation, id, version, offset)
    }

    pub fn type_definition(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        self.places(Places::TypeDefinition, id, version, offset)
    }

    pub fn references(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        self.places(Places::References, id, version, offset)
    }

    /// Whether the name at the UTF-16 `offset` can be renamed: `{start, end, name,
    /// textOccurrences, plugin}` (UTF-16; `plugin` the plugin that answered, `null` for a
    /// language server), `{problem, plugin}` (why not, a message key of `plugin`), or `null`.
    pub fn prepare_rename(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        let routed = self.routed(id, Some(version), Some("renameProvider"), "rename")?;
        let this = self.this.clone();
        let found = self.ask(
            routed,
            "rename",
            Arc::new(move |answerer: &Answerer| match answerer {
                Answerer::Server(running, document) => {
                    let asked = running.server.request(
                        "textDocument/prepareRename",
                        features::position_params(document, offset),
                        DEFINITION_TIMEOUT,
                    );
                    // A server that does not prepare renames the word at the offset.
                    let answer = asked.unwrap_or(json!({ "defaultBehavior": true }));
                    Ok(prepared_by_server(document, offset, &answer))
                }
                Answerer::Code(def, document) => {
                    let servers = this
                        .upgrade()
                        .ok_or_else(|| Error::new("language.service.unavailable"))?;
                    let answer = servers.call_code(
                        def,
                        "prepareRename",
                        &language_services::place_params(document, offset),
                    )?;
                    language_services::prepared(&def.plugin, document, &answer)
                }
            }),
            Value::is_null,
            Value::clone,
        )?;
        Ok(found.unwrap_or(Value::Null))
    }

    /// The change set that renames the name at the UTF-16 `offset` to `new_name`: `{changeSet,
    /// plugin}` (`plugin` the plugin whose message keys it uses, `null` for a language server),
    /// `{problem, plugin}`, or `null` when no provider can.
    pub fn rename(
        &self,
        id: DocumentId,
        version: u64,
        offset: usize,
        new_name: &str,
        text_occurrences: bool,
    ) -> Result<Value> {
        let routed = self.routed(id, Some(version), Some("renameProvider"), "rename")?;
        let this = self.this.clone();
        let new_name = new_name.to_string();
        let found = self.ask(
            routed,
            "rename",
            Arc::new(move |answerer: &Answerer| {
                let servers = this
                    .upgrade()
                    .ok_or_else(|| Error::new("language.service.unavailable"))?;
                match answerer {
                    Answerer::Server(running, document) => {
                        let mut params = features::position_params(document, offset);
                        params["newName"] = json!(new_name);
                        let answer = running.server.request(
                            "textDocument/rename",
                            params,
                            REFERENCES_TIMEOUT,
                        )?;
                        if answer.is_null() {
                            return Ok(Value::Null);
                        }
                        let changes = servers.server_changes(&features::workspace_edit(&answer));
                        Ok(json!({
                            "changeSet": {
                                "title": "refactor.rename.title",
                                "titleParams": { "name": new_name },
                                "changes": changes,
                            },
                            "plugin": null,
                        }))
                    }
                    Answerer::Code(def, document) => {
                        let mut params = language_services::place_params(document, offset);
                        params["newName"] = json!(new_name);
                        params["textOccurrences"] = json!(text_occurrences);
                        let answer = servers.call_code(def, "rename", &params)?;
                        Ok(match answer.get("problem") {
                            _ if answer.is_null() => Value::Null,
                            Some(problem) => {
                                json!({ "problem": problem, "plugin": def.plugin.as_str() })
                            }
                            None => json!({ "changeSet": answer, "plugin": def.plugin.as_str() }),
                        })
                    }
                }
            }),
            Value::is_null,
            |answer: &Value| {
                json!(
                    answer["changeSet"]["changes"]
                        .as_array()
                        .map_or(0, Vec::len)
                )
            },
        )?;
        Ok(found.unwrap_or(Value::Null))
    }

    /// What a move at the UTF-16 `offset` moves: `{kind, name, from, packages, plugin}`,
    /// `{problem, plugin}`, or `null`. Only plugins' services answer: servers have no word for
    /// it.
    pub fn prepare_move(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        self.ask_move(id, version, "prepareMove", offset, None)
    }

    /// The change set that moves what `prepare_move` names to `to` (`{target}`, where to as
    /// the plugin names it, such as a package; or `{folder}`, a folder): `{changeSet, plugin}`,
    /// `{problem, plugin}`, or `null`.
    pub fn move_to(&self, id: DocumentId, version: u64, offset: usize, to: Value) -> Result<Value> {
        self.ask_move(id, version, "move", offset, Some(to))
    }

    fn ask_move(
        &self,
        id: DocumentId,
        version: u64,
        method: &'static str,
        offset: usize,
        target: Option<Value>,
    ) -> Result<Value> {
        let routed = self.routed(id, Some(version), Some(NO_SERVER), "move")?;
        let this = self.this.clone();
        let found = self.ask(
            routed,
            "move",
            Arc::new(move |answerer: &Answerer| {
                let Answerer::Code(def, document) = answerer else {
                    return Ok(Value::Null);
                };
                let servers = this
                    .upgrade()
                    .ok_or_else(|| Error::new("language.service.unavailable"))?;
                let mut params = language_services::place_params(document, offset);
                for key in ["target", "folder"] {
                    if let Some(value) = target.as_ref().and_then(|t| t.get(key)) {
                        params[key] = value.clone();
                    }
                }
                let answer = servers.call_code(def, method, &params)?;
                let plugin = def.plugin.as_str();
                Ok(match answer.get("problem") {
                    _ if answer.is_null() => Value::Null,
                    Some(problem) => json!({ "problem": problem, "plugin": plugin }),
                    None if target.is_some() => json!({ "changeSet": answer, "plugin": plugin }),
                    None => {
                        let mut subject = answer;
                        subject["plugin"] = json!(plugin);
                        subject
                    }
                })
            }),
            Value::is_null,
            Value::clone,
        )?;
        Ok(found.unwrap_or(Value::Null))
    }

    /// What extracting the UTF-16 selection `start..end` into `kind` takes: `{start, end, type,
    /// names, occurrences, plugin}`, `{choices, plugin}` when the cursor has several
    /// expressions around it, `{problem, plugin}`, or `null`. Only plugins' services answer.
    pub fn prepare_extract(
        &self,
        id: DocumentId,
        version: u64,
        (start, end): (usize, usize),
        kind: &str,
    ) -> Result<Value> {
        self.ask_extract(
            id,
            version,
            "prepareExtract",
            (start, end),
            json!({ "kind": kind }),
        )
    }

    /// The change set that extracts the expression at `start..end` into `kind` named `name`
    /// (every occurrence when `all`): `{changeSet, plugin}`, `{problem, plugin}`, or `null`.
    pub fn extract(
        &self,
        id: DocumentId,
        version: u64,
        (start, end): (usize, usize),
        kind: &str,
        name: &str,
        all: bool,
    ) -> Result<Value> {
        self.ask_extract(
            id,
            version,
            "extract",
            (start, end),
            json!({ "kind": kind, "name": name, "all": all }),
        )
    }

    /// What an inline at the UTF-16 `offset` writes out: `{kind, name, occurrences, here,
    /// plugin}`, `{problem, plugin}`, or `null`. Only plugins' services answer.
    pub fn prepare_inline(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        self.ask_inline(id, version, "prepareInline", offset, None)
    }

    /// The change set that inlines what the name at `offset` stands for, everywhere when
    /// `all`: `{changeSet, plugin}`, `{problem, plugin}`, or `null`.
    pub fn inline(&self, id: DocumentId, version: u64, offset: usize, all: bool) -> Result<Value> {
        self.ask_inline(id, version, "inline", offset, Some(all))
    }

    fn ask_inline(
        &self,
        id: DocumentId,
        version: u64,
        method: &'static str,
        offset: usize,
        all: Option<bool>,
    ) -> Result<Value> {
        let extra = all.map_or_else(|| json!({}), |all| json!({ "all": all }));
        self.ask_refactoring(id, version, "inline", method, offset, extra, all.is_some())
    }

    /// Asks the plugins' services of `capability` with `method` about the UTF-16 `offset` of
    /// the document, `extra` added to the place: `{changeSet, plugin}` when `changes`, else
    /// what the service answered with `plugin`; `{problem, plugin}`; or `null`.
    #[allow(clippy::too_many_arguments)]
    fn ask_refactoring(
        &self,
        id: DocumentId,
        version: u64,
        capability: &'static str,
        method: &'static str,
        offset: usize,
        extra: Value,
        changes: bool,
    ) -> Result<Value> {
        let routed = self.routed(id, Some(version), Some(NO_SERVER), capability)?;
        let this = self.this.clone();
        let found = self.ask(
            routed,
            capability,
            Arc::new(move |answerer: &Answerer| {
                let Answerer::Code(def, document) = answerer else {
                    return Ok(Value::Null);
                };
                let servers = this
                    .upgrade()
                    .ok_or_else(|| Error::new("language.service.unavailable"))?;
                let mut params = language_services::place_params(document, offset);
                if let Value::Object(extra) = &extra {
                    for (key, value) in extra {
                        params[key] = value.clone();
                    }
                }
                let answer = servers.call_code(def, method, &params)?;
                let plugin = def.plugin.as_str();
                Ok(match answer.get("problem") {
                    _ if answer.is_null() => Value::Null,
                    Some(problem) => json!({ "problem": problem, "plugin": plugin }),
                    None if changes => json!({ "changeSet": answer, "plugin": plugin }),
                    None => {
                        let mut subject = answer;
                        subject["plugin"] = json!(plugin);
                        subject
                    }
                })
            }),
            Value::is_null,
            Value::clone,
        )?;
        Ok(found.unwrap_or(Value::Null))
    }

    /// The signature of the method at the UTF-16 `offset`: `{name, returnType, parameters,
    /// methods, plugin}`, `{problem, plugin}`, or `null`. Only plugins' services answer.
    pub fn prepare_signature(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        self.ask_signature(id, version, "prepareChangeSignature", offset, None)
    }

    /// The change set that gives the method at `offset` the signature `signature`:
    /// `{changeSet, plugin}`, `{problem, plugin}`, or `null`.
    pub fn change_signature(
        &self,
        id: DocumentId,
        version: u64,
        offset: usize,
        signature: Value,
    ) -> Result<Value> {
        self.ask_signature(id, version, "changeSignature", offset, Some(signature))
    }

    fn ask_signature(
        &self,
        id: DocumentId,
        version: u64,
        method: &'static str,
        offset: usize,
        signature: Option<Value>,
    ) -> Result<Value> {
        let changes = signature.is_some();
        let extra = signature.map_or_else(|| json!({}), |s| json!({ "signature": s }));
        self.ask_refactoring(
            id,
            version,
            "changeSignature",
            method,
            offset,
            extra,
            changes,
        )
    }

    /// What deleting the name at the UTF-16 `offset` deletes: `{kind, name, usages, plugin}`,
    /// `{problem, plugin}`, or `null`. Only plugins' services answer.
    pub fn prepare_safe_delete(
        &self,
        id: DocumentId,
        version: u64,
        offset: usize,
    ) -> Result<Value> {
        self.ask_refactoring(
            id,
            version,
            "safeDelete",
            "prepareSafeDelete",
            offset,
            json!({}),
            false,
        )
    }

    /// The change set that deletes the name at `offset`, its usages warnings: `{changeSet,
    /// plugin}`, `{problem, plugin}`, or `null`.
    pub fn safe_delete(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        self.ask_refactoring(
            id,
            version,
            "safeDelete",
            "safeDelete",
            offset,
            json!({}),
            true,
        )
    }

    /// The members of the class at `offset` and where they can go `up` or down: `{class,
    /// members, targets, plugin}`, `{problem, plugin}`, or `null`.
    pub fn prepare_move_members(
        &self,
        id: DocumentId,
        version: u64,
        offset: usize,
        up: bool,
    ) -> Result<Value> {
        let extra = json!({ "direction": if up { "up" } else { "down" } });
        self.ask_refactoring(
            id,
            version,
            "moveMembers",
            "prepareMoveMembers",
            offset,
            extra,
            false,
        )
    }

    /// The change set that moves members of the class at `offset`, as `asked` (`{direction,
    /// members, target, abstract}`): `{changeSet, plugin}`, `{problem, plugin}`, or `null`.
    pub fn move_members(
        &self,
        id: DocumentId,
        version: u64,
        offset: usize,
        asked: Value,
    ) -> Result<Value> {
        self.ask_refactoring(
            id,
            version,
            "moveMembers",
            "moveMembers",
            offset,
            asked,
            true,
        )
    }

    /// The fixes for the problems at the UTF-16 `offset`: `{fixes, plugin}` or `null`. Only
    /// plugins' services answer.
    pub fn quick_fixes(&self, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        self.ask_refactoring(
            id,
            version,
            "quickFix",
            "quickFixes",
            offset,
            json!({}),
            false,
        )
    }

    /// The change set of the fix `fix` for the problems at `offset`: `{changeSet, plugin}`,
    /// `{problem, plugin}`, or `null`.
    pub fn quick_fix(
        &self,
        id: DocumentId,
        version: u64,
        offset: usize,
        fix: &str,
    ) -> Result<Value> {
        self.ask_refactoring(
            id,
            version,
            "quickFix",
            "quickFix",
            offset,
            json!({ "fix": fix }),
            true,
        )
    }

    fn ask_extract(
        &self,
        id: DocumentId,
        version: u64,
        method: &'static str,
        (start, end): (usize, usize),
        asked: Value,
    ) -> Result<Value> {
        let routed = self.routed(id, Some(version), Some(NO_SERVER), "extract")?;
        let this = self.this.clone();
        let found = self.ask(
            routed,
            "extract",
            Arc::new(move |answerer: &Answerer| {
                let Answerer::Code(def, document) = answerer else {
                    return Ok(Value::Null);
                };
                let servers = this
                    .upgrade()
                    .ok_or_else(|| Error::new("language.service.unavailable"))?;
                let mut params = language_services::place_params(document, start);
                if let Some(params) = params.as_object_mut() {
                    params.remove("offset");
                }
                params["start"] = json!(language_services::byte_offset(&document.text, start));
                params["end"] = json!(language_services::byte_offset(&document.text, end));
                if let Some(asked) = asked.as_object() {
                    for (key, value) in asked {
                        params[key.as_str()] = value.clone();
                    }
                }
                let answer = servers.call_code(def, method, &params)?;
                let plugin = def.plugin.as_str();
                if method == "prepareExtract" {
                    return language_services::extract_prepared(&def.plugin, document, &answer);
                }
                Ok(match answer.get("problem") {
                    _ if answer.is_null() => Value::Null,
                    Some(problem) => json!({ "problem": problem, "plugin": plugin }),
                    None => json!({ "changeSet": answer, "plugin": plugin }),
                })
            }),
            Value::is_null,
            Value::clone,
        )?;
        Ok(found.unwrap_or(Value::Null))
    }

    /// A server's workspace edit as the changes of a change set: offsets in bytes of each
    /// file as it is now (open in an editor or on disk), each edit with the text it replaces.
    fn server_changes(&self, edits: &[features::FileEdit]) -> Vec<Value> {
        edits
            .iter()
            .filter_map(|edit| match edit {
                features::FileEdit::Edit { path, edits } => {
                    let text = self
                        .documents
                        .text_of(path)
                        .or_else(|| self.documents.disk_text(path))?;
                    let lines = devforge_lsp_bridge::lines::LineIndex::new(&text);
                    let edits: Vec<Value> = edits
                        .iter()
                        .map(|(range, new)| {
                            let (from, to) = lines.offsets(*range);
                            let start = language_services::byte_offset(&text, from);
                            let end = language_services::byte_offset(&text, to);
                            json!({ "start": start, "end": end, "old": &text[start..end], "text": new })
                        })
                        .collect();
                    Some(json!({ "path": path, "kind": "edit", "edits": edits }))
                }
                features::FileEdit::Create { path } => {
                    Some(json!({ "path": path, "kind": "create", "text": "" }))
                }
                features::FileEdit::Rename { from, to } => {
                    Some(json!({ "path": from, "kind": "move", "to": to }))
                }
                features::FileEdit::Delete { path } => {
                    Some(json!({ "path": path, "kind": "delete" }))
                }
            })
            .collect()
    }

    /// The items of the hierarchy `kind` at `offset`, from the first provider that knows.
    pub fn hierarchy(
        &self,
        kind: Hierarchy,
        id: DocumentId,
        version: u64,
        offset: usize,
    ) -> Result<Value> {
        let capability = kind.capability();
        let routed = self.routed(id, Some(version), Some(kind.server_provider()), capability)?;
        let this = self.this.clone();
        let found = self.ask(
            routed,
            capability,
            Arc::new(move |answerer: &Answerer| match answerer {
                Answerer::Server(running, document) => {
                    let params = features::position_params(document, offset);
                    let answer = running.server.request(
                        kind.prepare_method(),
                        params,
                        REFERENCES_TIMEOUT,
                    )?;
                    Ok(features::hierarchy_items(&answer, &running.def.provider()))
                }
                Answerer::Code(def, document) => {
                    let servers = this
                        .upgrade()
                        .ok_or_else(|| Error::new("language.service.unavailable"))?;
                    let answer = servers.call_code(
                        def,
                        kind.capability(),
                        &language_services::place_params(document, offset),
                    )?;
                    servers.code_items(def, &answer)
                }
            }),
            |found: &Vec<features::HierarchyItem>| found.is_empty(),
            |found: &Vec<features::HierarchyItem>| {
                json!(found.iter().map(|i| i.name.clone()).collect::<Vec<_>>())
            },
        )?;
        to_value(&found.unwrap_or_default())
    }

    /// What is in `direction` of an item of the hierarchy `kind` that `provider` answered for
    /// the document `id`; `data` is the provider's own item.
    pub fn hierarchy_children(
        &self,
        kind: Hierarchy,
        id: DocumentId,
        direction: &str,
        provider: &str,
        data: &Value,
    ) -> Result<Value> {
        let Some(method) = kind.children_method(direction) else {
            return Err(Error::new("language.hierarchy.direction").with("direction", direction));
        };
        let routed = self.routed(id, None, Some(kind.server_provider()), kind.capability())?;
        let Some((_, answerer)) = routed.into_iter().find(|(name, _)| name == provider) else {
            return Err(Error::new("language.service.unavailable").with("provider", provider));
        };
        let found = match &answerer {
            Answerer::Server(running, _) => {
                let answer =
                    running
                        .server
                        .request(method, json!({ "item": data }), REFERENCES_TIMEOUT)?;
                match kind {
                    Hierarchy::Type => features::hierarchy_items(&answer, provider),
                    Hierarchy::Call => {
                        let file = data["uri"]
                            .as_str()
                            .and_then(location_path)
                            .map(PathBuf::from);
                        features::call_items(
                            &answer,
                            provider,
                            direction == "incoming",
                            file.as_deref(),
                        )
                    }
                }
            }
            Answerer::Code(def, _) => {
                let answer = self.call_code(
                    def,
                    kind.capability(),
                    &json!({ "item": data, "direction": direction }),
                )?;
                self.code_items(def, &answer)?
            }
        };
        to_value(&found)
    }

    /// Calls `method` of the code of the service `def` with `args`.
    fn call_code(&self, def: &ServiceDef, method: &str, args: &Value) -> Result<Value> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("language.service.unavailable"))?;
        caller(&def.plugin, &def.implementation, method, args)
    }

    /// The hierarchy items of an answer of the service `def`.
    fn code_items(&self, def: &ServiceDef, answer: &Value) -> Result<Vec<features::HierarchyItem>> {
        language_services::hierarchy_items(&def.plugin, &def.provider(), answer, |path| {
            self.documents
                .text_of(path)
                .or_else(|| std::fs::read_to_string(path).ok())
        })
    }

    /// The places `kind` asks for about what is at `offset`, from the first provider that knows.
    fn places(&self, kind: Places, id: DocumentId, version: u64, offset: usize) -> Result<Value> {
        let capability = kind.capability();
        let mut routed =
            self.routed(id, Some(version), Some(kind.server_provider()), capability)?;
        routed.splice(0..0, self.injected(id, offset, capability));
        let this = self.this.clone();
        let found = self.ask(
            routed,
            capability,
            Arc::new(move |answerer: &Answerer| match answerer {
                Answerer::Server(running, document) => {
                    let mut params = features::position_params(document, offset);
                    if matches!(kind, Places::References) {
                        params["context"] = json!({ "includeDeclaration": true });
                    }
                    let answer =
                        running
                            .server
                            .request(kind.server_method(), params, kind.timeout())?;
                    let mut found = features::targets(&answer);
                    for target in &mut found {
                        target.path = running.def.shown(std::mem::take(&mut target.path));
                    }
                    Ok(found)
                }
                Answerer::Code(def, document) => {
                    let servers = this
                        .upgrade()
                        .ok_or_else(|| Error::new("language.service.unavailable"))?;
                    let caller = servers
                        .caller
                        .get()
                        .ok_or_else(|| Error::new("language.service.unavailable"))?;
                    let answer = caller(
                        &def.plugin,
                        &def.implementation,
                        capability,
                        &language_services::place_params(document, offset),
                    )?;
                    let answer = language_services::on_host(document, answer);
                    language_services::targets(&def.plugin, &answer, |path| {
                        servers
                            .documents
                            .text_of(path)
                            .or_else(|| std::fs::read_to_string(path).ok())
                    })
                }
            }),
            |found: &Vec<features::Target>| found.is_empty(),
            |found: &Vec<features::Target>| {
                let mut places: Vec<String> = found
                    .iter()
                    .map(|t| format!("{}:{}", t.path.display(), t.range.start.line))
                    .collect();
                places.sort_unstable();
                json!(places)
            },
        )?;
        let found = found.unwrap_or_default();
        // A jump to one place goes there; usages are listed however many.
        if found.is_empty() || (found.len() < 2 && !matches!(kind, Places::References)) {
            return to_value(&found);
        }
        // Several to choose from: each with the text of its line.
        let mut texts: HashMap<PathBuf, Option<String>> = HashMap::new();
        let mut places = Vec::with_capacity(found.len());
        for target in found {
            let text = texts.entry(target.path.clone()).or_insert_with(|| {
                self.documents
                    .text_of(&target.path)
                    .or_else(|| std::fs::read_to_string(&target.path).ok())
            });
            let mut place = to_value(&target)?;
            if let Some(line) = text
                .as_deref()
                .and_then(|t| t.lines().nth(target.range.start.line as usize))
            {
                place["preview"] = json!(preview(line));
            }
            places.push(place);
        }
        Ok(Value::Array(places))
    }

    /// The routes the user can choose among: for each language a server is declared for, each
    /// capability with its providers in their order and the user's choice (`auto`, `off` or a
    /// provider).
    pub fn routes(&self) -> Value {
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner()).clone();
        let services = self
            .services
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let mut languages: Vec<String> = Vec::new();
        for language in defs
            .iter()
            .map(|d| &d.language_id)
            .chain(services.iter().map(|d| &d.language))
        {
            if !languages.contains(language) {
                languages.push(language.clone());
            }
        }
        let routes = self
            .settings
            .get()
            .and_then(|settings| settings.settings().get(capability_routes::ROUTES));
        let languages: Vec<Value> = languages
            .into_iter()
            .map(|language| {
                let capabilities: Vec<Value> = capability_routes::CAPABILITIES
                    .iter()
                    .map(|capability| {
                        let mut candidates: Vec<(String, Value)> = defs
                            .iter()
                            .filter(|d| d.language_id == language)
                            .map(|d| {
                                let entry = json!({
                                    "id": d.provider(),
                                    "plugin": d.plugin,
                                    "name": d.plugin_name,
                                    "server": d.id,
                                });
                                (d.provider(), entry)
                            })
                            .collect();
                        candidates.extend(
                            services
                                .iter()
                                .filter(|d| d.language == language && d.answers(capability))
                                .map(|d| {
                                    let entry = json!({
                                        "id": d.provider(),
                                        "plugin": d.plugin,
                                        "name": d.plugin_name,
                                        "server": d.id,
                                    });
                                    (d.provider(), entry)
                                }),
                        );
                        let defaults = self.routes.defaults(&language, capability);
                        let providers: Vec<Value> =
                            capability_routes::order(candidates, &defaults, None)
                                .into_iter()
                                .map(|(_, entry)| entry)
                                .collect();
                        let choice =
                            capability_routes::choice(routes.as_ref(), &language, capability)
                                .unwrap_or_else(|| capability_routes::AUTO.to_string());
                        json!({ "id": capability, "providers": providers, "choice": choice })
                    })
                    .collect();
                json!({ "id": language, "capabilities": capabilities })
            })
            .collect();
        json!({ "languages": languages })
    }

    /// Answers `plugin`'s own `language/configure`, `language/start` and `language/execute`
    /// about one of its servers for a project.
    pub fn plugin_request(&self, plugin: &PluginId, method: &str, params: Value) -> Result<Value> {
        if method == "language/request" {
            return self.forward(plugin, from_value(params)?);
        }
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
                let started = self.start_asked(&key, &declared);
                if started {
                    self.start(key, declared);
                }
                Ok(json!({ "started": started }))
            }
            "language/execute" => {
                let running = self.started(key, declared)?;
                let command = params.command.ok_or_else(|| {
                    Error::new("process.rpc.invalid-params").with("reason", "command")
                })?;
                running.server.request(
                    "workspace/executeCommand",
                    json!({ "command": command, "arguments": params.arguments }),
                    EXECUTE_TIMEOUT,
                )
            }
            _ => Err(Error::new("process.rpc.method-not-found").with("method", method)),
        }
    }

    /// Sends `plugin`'s own request to one of its servers: the one of the project named, else
    /// any running (for what is not about one project, such as a library's class file). The
    /// lifecycle stays the core's.
    fn forward(&self, plugin: &PluginId, params: RequestParams) -> Result<Value> {
        if matches!(params.method.as_str(), "initialize" | "shutdown" | "exit")
            || params.method.starts_with("textDocument/did")
        {
            return Err(
                Error::new("language.request-refused").with("method", params.method.as_str())
            );
        }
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
        let running = match params.project {
            Some(project) => {
                self.started((project, plugin.clone(), params.server.clone()), declared)?
            }
            None => {
                let state = lock(&self.state);
                state
                    .servers
                    .iter()
                    .find_map(|((_, owner, server), slot)| match slot {
                        Slot::Ready(running) if owner == plugin && *server == params.server => {
                            Some(Arc::clone(running))
                        }
                        _ => None,
                    })
                    .ok_or_else(|| {
                        Error::new("language.server-not-running")
                            .with("server", params.server.as_str())
                    })?
            }
        };
        running
            .server
            .request(&params.method, params.params, EXECUTE_TIMEOUT)
    }

    /// Whether the plugin's `language/start` starts the server of `key`: one that waits for
    /// it, or one that gave up (its failures forgotten), with the project's open documents it
    /// takes. Not one that runs or is starting.
    fn start_asked(&self, key: &Key, def: &ServerDef) -> bool {
        let windows: Vec<String> = {
            let mut state = lock(&self.state);
            if state.parked.remove(key) {
                return true;
            }
            if state.servers.contains_key(key) {
                return false;
            }
            state
                .windows
                .iter()
                .filter(|(_, root)| **root == key.0)
                .map(|(window, _)| window.clone())
                .collect()
        };
        // Read without holding the servers' state: documents tell the servers of their own.
        let documents: Vec<DocumentId> = self
            .documents
            .open_documents()
            .into_iter()
            .filter(|document| document.windows.iter().any(|w| windows.contains(w)))
            .filter(|document| def.takes(Path::new(&document.path)))
            .map(|document| document.id)
            .collect();
        let mut state = lock(&self.state);
        if state.servers.contains_key(key) {
            return false;
        }
        state.failures.remove(key);
        state.servers.insert(key.clone(), Slot::Starting(documents));
        true
    }

    /// The server of `key`, started first and waited for when it is not running.
    fn started(&self, key: Key, def: ServerDef) -> Result<Arc<Running>> {
        let failed = || {
            Error::new("language.server-failed")
                .with("plugin", key.1.as_str())
                .with("server", key.2.as_str())
        };
        let failures = {
            let mut state = lock(&self.state);
            let failures = state.failures.get(&key).copied().unwrap_or(0);
            match state.servers.get(&key) {
                Some(Slot::Ready(running)) => return Ok(Arc::clone(running)),
                Some(Slot::Starting(_)) => {}
                None if failures >= MAX_FAILURES => return Err(failed()),
                None => {
                    state
                        .servers
                        .insert(key.clone(), Slot::Starting(Vec::new()));
                    drop(state);
                    self.start(key.clone(), def);
                }
            }
            failures
        };
        let deadline = std::time::Instant::now() + EXECUTE_START_TIMEOUT;
        while std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
            let state = lock(&self.state);
            match state.servers.get(&key) {
                Some(Slot::Ready(running)) => return Ok(Arc::clone(running)),
                Some(Slot::Starting(_)) => {}
                None => return Err(failed()),
            }
            if state.failures.get(&key).copied().unwrap_or(0) > failures {
                return Err(failed());
            }
        }
        Err(Error::new("language.server-failed")
            .with("plugin", key.1.as_str())
            .with("server", key.2.as_str()))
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
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request(
            "language/routes",
            move |_params, _context| Ok(this.routes()),
        )?;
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
        router.request("language/signatureHelp", move |params, _context| {
            let params: AtParams = from_value(params)?;
            let found = this.signature_help(
                params.id,
                params.version,
                params.offset,
                params.trigger.as_deref(),
            )?;
            Ok(json!({ "version": params.version, "help": found }))
        })?;
        let this = Arc::clone(self);
        router.request("language/inlayHints", move |params, _context| {
            let params: RangeParams = from_value(params)?;
            let hints = this.inlay_hints(params.id, params.version, params.from, params.to)?;
            Ok(json!({ "version": params.version, "hints": hints }))
        })?;
        let this = Arc::clone(self);
        router.request("language/outline", move |params, _context| {
            let params: VersionParams = from_value(params)?;
            let outline = this.outline(params.id, params.version)?;
            Ok(json!({ "version": params.version, "outline": outline }))
        })?;
        let this = Arc::clone(self);
        router.request("language/definition", move |params, _context| {
            let params: AtParams = from_value(params)?;
            this.definition(params.id, params.version, params.offset)
        })?;
        let this = Arc::clone(self);
        router.request("language/implementation", move |params, _context| {
            let params: AtParams = from_value(params)?;
            this.implementation(params.id, params.version, params.offset)
        })?;
        let this = Arc::clone(self);
        router.request("language/typeDefinition", move |params, _context| {
            let params: AtParams = from_value(params)?;
            this.type_definition(params.id, params.version, params.offset)
        })?;
        let this = Arc::clone(self);
        router.request("language/references", move |params, _context| {
            let params: AtParams = from_value(params)?;
            this.references(params.id, params.version, params.offset)
        })?;
        let this = Arc::clone(self);
        router.request("language/prepareRename", move |params, _context| {
            let params: AtParams = from_value(params)?;
            this.prepare_rename(params.id, params.version, params.offset)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("language/rename", move |params, _context| {
            let params: RenameParams = from_value(params)?;
            let answer = this.rename(
                params.id,
                params.version,
                params.offset,
                &params.new_name,
                params.text_occurrences,
            )?;
            Ok(this.completed(&label, answer, params.text_occurrences))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("language/moveFiles", move |params, _context| {
            let MoveFilesParams { path, to, mentions } = from_value(params)?;
            this.move_files(&label, &path, &to, mentions)
        })?;
        let this = Arc::clone(self);
        router.request("language/prepareMove", move |params, _context| {
            let params: AtParams = from_value(params)?;
            this.prepare_move(params.id, params.version, params.offset)
        })?;
        let this = Arc::clone(self);
        router.request(
            "language/prepareChangeSignature",
            move |params, _context| {
                let params: AtParams = from_value(params)?;
                this.prepare_signature(params.id, params.version, params.offset)
            },
        )?;
        let this = Arc::clone(self);
        router.request("language/changeSignature", move |params, _context| {
            let params: SignatureParams = from_value(params)?;
            this.change_signature(params.id, params.version, params.offset, params.signature)
        })?;
        let this = Arc::clone(self);
        router.request("language/prepareSafeDelete", move |params, _context| {
            let params: AtParams = from_value(params)?;
            this.prepare_safe_delete(params.id, params.version, params.offset)
        })?;
        let this = Arc::clone(self);
        router.request("language/safeDelete", move |params, _context| {
            let params: AtParams = from_value(params)?;
            this.safe_delete(params.id, params.version, params.offset)
        })?;
        let this = Arc::clone(self);
        router.request("language/prepareMoveMembers", move |params, _context| {
            let params: MembersParams = from_value(params)?;
            this.prepare_move_members(
                params.id,
                params.version,
                params.offset,
                params.direction == "up",
            )
        })?;
        let this = Arc::clone(self);
        router.request("language/moveMembers", move |params, _context| {
            let params: MoveMembersParams = from_value(params)?;
            let asked = json!({
                "direction": params.direction,
                "members": params.members,
                "target": params.target,
                "abstract": params.abstract_members,
            });
            this.move_members(params.id, params.version, params.offset, asked)
        })?;
        let this = Arc::clone(self);
        router.request("language/quickFixes", move |params, _context| {
            let params: AtParams = from_value(params)?;
            this.quick_fixes(params.id, params.version, params.offset)
        })?;
        let this = Arc::clone(self);
        router.request("language/quickFix", move |params, _context| {
            let params: QuickFixParams = from_value(params)?;
            this.quick_fix(params.id, params.version, params.offset, &params.fix)
        })?;
        let this = Arc::clone(self);
        router.request("language/prepareInline", move |params, _context| {
            let params: AtParams = from_value(params)?;
            this.prepare_inline(params.id, params.version, params.offset)
        })?;
        let this = Arc::clone(self);
        router.request("language/inline", move |params, _context| {
            let params: InlineParams = from_value(params)?;
            this.inline(params.id, params.version, params.offset, params.all)
        })?;
        let this = Arc::clone(self);
        router.request("language/prepareExtract", move |params, _context| {
            let params: ExtractParams = from_value(params)?;
            this.prepare_extract(
                params.id,
                params.version,
                (params.start, params.end),
                &params.kind,
            )
        })?;
        let this = Arc::clone(self);
        router.request("language/extract", move |params, _context| {
            let params: ExtractParams = from_value(params)?;
            this.extract(
                params.id,
                params.version,
                (params.start, params.end),
                &params.kind,
                &params.name,
                params.all,
            )
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("language/move", move |params, _context| {
            let params: MoveParams = from_value(params)?;
            let to = match (params.target, params.folder) {
                (Some(target), _) => json!({ "target": target }),
                (None, Some(folder)) => json!({ "folder": folder }),
                (None, None) => return Err(Error::new("language.move.no-target")),
            };
            let answer = this.move_to(params.id, params.version, params.offset, to)?;
            Ok(this.completed(&label, answer, params.mentions))
        })?;
        let this = Arc::clone(self);
        router.request("language/hierarchy", move |params, _context| {
            let params: HierarchyParams = from_value(params)?;
            this.hierarchy(params.kind, params.id, params.version, params.offset)
        })?;
        let this = Arc::clone(self);
        router.request("language/hierarchyChildren", move |params, _context| {
            let params: ChildrenParams = from_value(params)?;
            this.hierarchy_children(
                params.kind,
                params.id,
                &params.direction,
                &params.provider,
                &params.data,
            )
        })?;
        Ok(())
    }
}

/// The longest line text shown beside a place.
const PREVIEW_CHARS: usize = 160;

/// `line` as shown beside a place: trimmed, and cut when long.
fn preview(line: &str) -> String {
    let line = line.trim();
    match line.char_indices().nth(PREVIEW_CHARS) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line.to_string(),
    }
}

/// How a server is to be started.
#[derive(Debug, Clone, PartialEq)]
struct Launched {
    command: ServerCommand,
    folders: Vec<PathBuf>,
    initialization_options: Value,
    settings: Value,
}

/// What a plugin's code answers when its server is to start.
#[derive(Debug, Clone, PartialEq)]
enum Start {
    Now(Launched),
    /// The plugin sees to it: it asks, downloads or offers what is needed.
    Later,
    /// It is not there and the plugin does not get it by itself.
    Missing(Lack),
}

/// What a plugin says about its missing server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lack {
    /// The key of the text that says what is missing.
    pub message: String,
    /// A button beside it, whose press the plugin hears of.
    pub action: Option<crate::plugin_notices::NoticeAction>,
}

/// The start of `def` its plugin's code answered.
fn launch_answer(def: &ServerDef, root: &Path, answer: &Value) -> Result<Start> {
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
        folders: Vec<PathBuf>,
        #[serde(default)]
        initialization_options: Option<Value>,
        #[serde(default)]
        settings: Value,
    }
    if let Some(text) = answer["missing"].as_str() {
        let action = &answer["action"];
        let action = (!action.is_null()).then(|| from_value(action.clone()));
        return Ok(Start::Missing(Lack {
            message: text.to_string(),
            action: action.transpose()?,
        }));
    }
    if answer["waiting"] == json!(true) {
        return Ok(Start::Later);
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
    Ok(Start::Now(Launched {
        command: ServerCommand {
            program: parsed.command,
            args: parsed.args,
            env,
            cwd: parsed.cwd.unwrap_or_else(|| root.to_path_buf()),
        },
        folders: parsed.folders,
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
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    arguments: Vec<Value>,
}

#[derive(Debug, Deserialize)]
struct RequestParams {
    #[serde(default)]
    project: Option<PathBuf>,
    server: String,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: DocumentId,
}

#[derive(Debug, Deserialize)]
struct HierarchyParams {
    id: DocumentId,
    version: u64,
    offset: usize,
    kind: Hierarchy,
}

#[derive(Debug, Deserialize)]
struct ChildrenParams {
    id: DocumentId,
    kind: Hierarchy,
    direction: String,
    provider: String,
    data: Value,
}

#[derive(Debug, Deserialize)]
struct QuickFixParams {
    id: DocumentId,
    version: u64,
    offset: usize,
    fix: String,
}

#[derive(Debug, Deserialize)]
struct MembersParams {
    id: DocumentId,
    version: u64,
    offset: usize,
    /// `up` or `down`.
    direction: String,
}

#[derive(Debug, Deserialize)]
struct MoveMembersParams {
    id: DocumentId,
    version: u64,
    offset: usize,
    direction: String,
    /// The ids the plugin gave the members to move.
    members: Vec<usize>,
    #[serde(default)]
    target: Option<String>,
    #[serde(default, rename = "abstract")]
    abstract_members: Vec<usize>,
}

#[derive(Debug, Deserialize)]
struct SignatureParams {
    id: DocumentId,
    version: u64,
    offset: usize,
    /// `{name, returnType, parameters: [{name, type, from, default}]}`, for the plugin.
    signature: Value,
}

#[derive(Debug, Deserialize)]
struct InlineParams {
    id: DocumentId,
    version: u64,
    offset: usize,
    /// Every use, the declaration removed; else the use at the offset.
    #[serde(default)]
    all: bool,
}

#[derive(Debug, Deserialize)]
struct ExtractParams {
    id: DocumentId,
    version: u64,
    /// The selection, in UTF-16.
    start: usize,
    end: usize,
    /// What it becomes, a word of the plugin: `variable`, `constant`, `field`, `parameter`.
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    all: bool,
}

#[derive(Debug, Deserialize)]
struct MoveParams {
    id: DocumentId,
    version: u64,
    offset: usize,
    /// Where to, as the plugin names it (a package).
    #[serde(default)]
    target: Option<String>,
    /// Or a folder to move into.
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    mentions: bool,
}

#[derive(Debug, Deserialize)]
struct MoveFilesParams {
    path: PathBuf,
    /// What it becomes: its new path.
    to: PathBuf,
    /// Whether text for people that names what is in it changes too.
    #[serde(default)]
    mentions: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenameParams {
    id: DocumentId,
    version: u64,
    offset: usize,
    new_name: String,
    #[serde(default)]
    text_occurrences: bool,
}

#[derive(Debug, Deserialize)]
struct AtParams {
    id: DocumentId,
    version: u64,
    offset: usize,
    #[serde(default)]
    trigger: Option<String>,
}

/// A range of a document, in UTF-16.
#[derive(Debug, Deserialize)]
struct VersionParams {
    id: DocumentId,
    version: u64,
}

#[derive(Debug, Deserialize)]
struct RangeParams {
    id: DocumentId,
    version: u64,
    from: usize,
    to: usize,
}

/// What a server's `textDocument/prepareRename` answered (a range, `{range, placeholder}`,
/// `{defaultBehavior}` or `null`), for the editor: `{start, end, name, textOccurrences,
/// plugin}` in UTF-16, the word at `offset` for the default behavior.
fn prepared_by_server(
    document: &devforge_lsp_bridge::sync::SyncedDocument,
    offset: usize,
    answer: &Value,
) -> Value {
    let text = document.text();
    let units: Vec<u16> = text.encode_utf16().collect();
    let (start, end) = if let Some(range) = answer
        .get("range")
        .cloned()
        .or_else(|| answer.get("start").map(|_| answer.clone()))
        .and_then(|range| serde_json::from_value(range).ok())
    {
        document.lines().offsets(range)
    } else if answer.get("defaultBehavior").is_some() {
        let word = |unit: u16| {
            char::from_u32(u32::from(unit))
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$')
        };
        let offset = offset.min(units.len());
        let start = units[..offset]
            .iter()
            .rposition(|&u| !word(u))
            .map_or(0, |at| at + 1);
        let end = units[offset..]
            .iter()
            .position(|&u| !word(u))
            .map_or(units.len(), |at| offset + at);
        (start, end)
    } else {
        return Value::Null;
    };
    if start >= end || end > units.len() {
        return Value::Null;
    }
    let name = answer
        .get("placeholder")
        .and_then(Value::as_str)
        .map_or_else(
            || String::from_utf16_lossy(&units[start..end]),
            str::to_string,
        );
    json!({ "start": start, "end": end, "name": name, "textOccurrences": false, "plugin": null })
}

#[path = "language_moves.rs"]
mod moves;

#[cfg(test)]
#[path = "language_servers_test.rs"]
mod tests;
