//! External coding agents: the program of one installed on this computer (`ai_installed.rs`) or
//! set up by the user (`ai.externalAgents`, `{name: {command, args?, env?}}`) runs in the
//! workspace, and its session shows in the IDE. They speak the Agent Client Protocol, or a way
//! of their own that `ai_claude.rs` and `ai_codex.rs` tell as if it were.
//!
//! Those with a way of their own read and write the workspace's files themselves. What a file
//! was before a call that changes it is kept, so their changes can be taken back too; what they
//! change with commands cannot.
//!
//! The IDE is the protocol's client. What the agent says (`session/update`) goes to the window
//! as `aiAcp/update`; the calls it asks about (`session/request_permission`) go to the user as
//! `aiAcp/permission`. It reads files through the IDE (`fs/read_text_file`, which gives the
//! editor's text, never a file the AI ignore rules keep home) and writes through it
//! (`fs/write_text_file`, as a change set the session keeps to take back, never a file of the
//! AI's own setup, and only where the AI policy allows the agent to edit). It gets no terminal
//! of the IDE's.
//!
//! The agent's model is reached by the agent itself: the IDE's AI policy cannot cover it, so
//! a workspace where AI is off starts none.
//!
//! Errors: `acp.agent-unknown` (`agent`), `acp.config-invalid` (`agent`, `reason`),
//! `acp.version-unsupported` (`version`), `acp.auth-required` (`agent`), `acp.session-unknown`,
//! `acp.busy`, `acp.model-unknown` (`model`), `ai.image-invalid`, and those of [`crate::acp`].

use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::Duration;

use devforge_ai::{AgentMode, Picture};
use devforge_base::{CancellationToken, Error, Result};
use devforge_protocol::{Endpoint, Router};
use devforge_refactor::{ChangeSet, FileChange, Operation, TextChange, Undo};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::acp::{self, Incoming, Launch, Peer};
use crate::ai_acp_told::{self as told, Models, Spent};
use crate::ai_egress::Egress;
use crate::ai_ide_tools::protected;
use crate::ai_installed::{PROGRAMS, Speaks};
use crate::ai_paths::{Place, place};
use crate::ai_questions::{self, Question};
use crate::sessions::{Listeners, from_value, lock, to_value};
use crate::settings::SettingsService;
use crate::{ai_claude, ai_codex, ai_history};

pub const AGENTS: &str = "ai.externalAgents";
/// `{agent: model}`, as chosen in the window.
const MODELS: &str = "ai.agentModels";
const SETUP_TIMEOUT: Duration = Duration::from_secs(120);
/// For what an agent need not answer.
const ASIDE_TIMEOUT: Duration = Duration::from_secs(20);

/// An agent as the user set it up.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

/// What the IDE lends: the text of a file as the editor has it, and change sets applied and
/// taken back.
pub struct FileHost {
    pub read: Box<crate::ai_tools::TextReader>,
    pub apply: Box<crate::ai_ide_tools::Apply>,
    pub undo: Box<UndoFn>,
}

pub type UndoFn = dyn Fn(&Undo) -> Result<()> + Send + Sync;

/// How a turn ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// With a stop reason of the protocol.
    Stopped(&'static str),
    /// With what the agent says of it.
    Failed(String),
}

/// What a call asked about is answered with, and how.
struct Asked {
    /// The id of the agent's request.
    request: Value,
    /// Claude Code's: what the call was given, and the rules to keep when it is always allowed.
    input: Value,
    rules: Value,
}

/// A file as it was before a call that changes it: its text, none when there was no such file.
struct Before {
    file: PathBuf,
    relative: String,
    text: Option<String>,
    /// Whether it was there but is not text.
    other: bool,
}

/// An agent there is to work with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Agent {
    pub id: String,
    pub name: String,
}

/// A hosted session.
struct Live {
    agent: String,
    speaks: Speaks,
    /// Codex's id of the turn that runs.
    turn: Mutex<Option<String>>,
    /// Whether the user stopped the turn that runs.
    stopped: AtomicBool,
    /// The files each running call changes, by the call's id.
    before: Mutex<HashMap<String, Vec<Before>>>,
    /// What the agent tells of an earlier conversation while it is taken up again.
    replay: Mutex<Option<Vec<Value>>>,
    workspace: PathBuf,
    peer: Peer,
    /// The agent's id of the session, once made.
    remote: Mutex<Option<String>>,
    busy: AtomicBool,
    /// The agent's permission requests the user has yet to answer, by our id.
    asking: Mutex<HashMap<String, Asked>>,
    next_ask: AtomicU64,
    /// What the session's writes changed, to take back.
    undos: Mutex<Vec<Undo>>,
    /// Who waits for Claude Code to answer a control request, by its id.
    controls: Mutex<HashMap<String, mpsc::Sender<Value>>>,
    models: Mutex<Models>,
}

/// What an agent tells of itself when its session is made.
#[derive(Default)]
struct Opened {
    info: Value,
    modes: Value,
    models: Models,
    /// Whether it looks at pictures.
    images: bool,
}

/// The external agents' sessions.
pub struct ExternalAgents {
    settings: Arc<SettingsService>,
    egress: Arc<Egress>,
    files: std::sync::OnceLock<FileHost>,
    listeners: Arc<Listeners>,
    live: Mutex<HashMap<u64, Arc<Live>>>,
    next: AtomicU64,
}

impl std::fmt::Debug for ExternalAgents {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExternalAgents").finish_non_exhaustive()
    }
}

/// `path` as a file inside `root` and its relative form (`/`-separated), or `None` when it
/// is not absolute or leaves `root`.
pub fn inside(root: &Path, path: &Path) -> Option<(PathBuf, String)> {
    if !path.is_absolute() {
        return None;
    }
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            other => clean.push(other),
        }
    }
    let relative = clean.strip_prefix(root).ok()?;
    let parts: Vec<String> = relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| (clean.clone(), parts.join("/")))
}

/// The configured agents' names, in order.
pub fn agent_names(value: &Value) -> Vec<String> {
    value
        .as_object()
        .map(|map| {
            let mut names: Vec<String> = map.keys().cloned().collect();
            names.sort();
            names
        })
        .unwrap_or_default()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Started {
    pub session: u64,
    pub agent: String,
    /// The agent's own name and version, as it gave them.
    pub agent_info: Value,
    pub modes: Value,
    /// What was said and done before, of a conversation taken up again.
    pub history: Vec<Value>,
    pub models: Models,
    /// Whether it looks at pictures.
    pub images: bool,
}

/// What the IDE says of itself to agents of the Agent Client Protocol.
fn acp_client() -> Value {
    json!({
        "protocolVersion": acp::PROTOCOL_VERSION,
        "clientCapabilities": {
            "fs": { "readTextFile": true, "writeTextFile": true },
            "terminal": false
        },
        "clientInfo": { "name": "DevForge", "version": env!("CARGO_PKG_VERSION") },
    })
}

fn codex_client() -> Value {
    json!({ "clientInfo": {
        "name": "devforge", "title": "DevForge", "version": env!("CARGO_PKG_VERSION")
    } })
}

fn rpc_error(error: &Error) -> (i64, String) {
    let code = match error.code() {
        "acp.not-found" => acp::NOT_FOUND,
        "acp.params-invalid" => acp::INVALID_PARAMS,
        _ => acp::INTERNAL_ERROR,
    };
    (code, error.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadParams {
    path: PathBuf,
    #[serde(default)]
    line: Option<u64>,
    #[serde(default)]
    limit: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WriteParams {
    path: PathBuf,
    content: String,
}

impl ExternalAgents {
    pub fn new(settings: Arc<SettingsService>, egress: Arc<Egress>) -> Self {
        Self {
            settings,
            egress,
            files: std::sync::OnceLock::new(),
            listeners: Arc::new(Listeners::default()),
            live: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
        }
    }

    pub fn set_files(&self, files: FileHost) {
        let _ = self.files.set(files);
    }

    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    fn configured(&self) -> Value {
        self.settings
            .values(&[AGENTS.to_string()])
            .remove(AGENTS)
            .unwrap_or(Value::Null)
    }

    /// The agents installed, and those the user set up; one of theirs takes the place of an
    /// installed one with its name.
    pub fn agents(&self) -> Vec<Agent> {
        let own = agent_names(&self.configured());
        let installed = PROGRAMS
            .iter()
            .filter(|p| !own.iter().any(|name| name == p.id) && p.file(&self.settings).is_some())
            .map(|p| Agent {
                id: p.id.to_string(),
                name: p.name.to_string(),
            });
        installed
            .chain(own.iter().map(|name| Agent {
                id: name.clone(),
                name: name.clone(),
            }))
            .collect()
    }

    /// How to start `agent` in `workspace`, and what it speaks.
    fn launch(&self, agent: &str, workspace: &Path) -> Result<(Launch, Speaks)> {
        let cwd = Some(workspace.to_path_buf());
        if let Some(config) = self.configured().get(agent).cloned() {
            let config: AgentConfig = serde_json::from_value(config).map_err(|e| {
                Error::new("acp.config-invalid")
                    .with("agent", agent)
                    .with("reason", e.to_string())
            })?;
            let launch = Launch {
                command: config.command,
                args: config.args,
                env: config.env,
                cwd,
            };
            return Ok((launch, Speaks::Acp));
        }
        let unknown = || Error::new("acp.agent-unknown").with("agent", agent);
        let program = PROGRAMS
            .iter()
            .find(|p| p.id == agent)
            .ok_or_else(unknown)?;
        let file = program
            .file(&self.settings)
            .ok_or_else(|| Error::new("acp.not-installed").with("agent", program.name))?;
        let mut args: Vec<String> = program.args.iter().map(ToString::to_string).collect();
        if program.speaks == Speaks::Claude && !self.may_edit(workspace)? {
            args.extend(ai_claude::NO_EDITS.iter().map(ToString::to_string));
        }
        let launch = Launch {
            command: file.to_string_lossy().into_owned(),
            args,
            env: BTreeMap::new(),
            cwd,
        };
        Ok((launch, program.speaks))
    }

    fn may_edit(&self, workspace: &Path) -> Result<bool> {
        Ok(self.egress.policy(Some(workspace))?.agent_mode >= AgentMode::Edit)
    }

    fn session(&self, id: u64) -> Result<Arc<Live>> {
        lock(&self.live)
            .get(&id)
            .cloned()
            .ok_or_else(|| Error::new("acp.session-unknown"))
    }

    /// Fails unless the user lets the agents' earlier conversations be read.
    fn history_allowed(&self) -> Result<()> {
        let on = self.settings.settings().get(ai_history::SETTING);
        if on == Some(Value::Bool(true)) {
            Ok(())
        } else {
            Err(Error::new("acp.history-off"))
        }
    }

    /// The earlier conversations with `agent` in `workspace`, the latest first.
    pub fn history(&self, agent: &str, workspace: &Path) -> Result<Vec<ai_history::Talk>> {
        self.history_allowed()?;
        if !self.egress.policy(Some(workspace))?.enabled {
            return Err(Error::new("ai.disabled"));
        }
        let (launch, speaks) = self.launch(agent, workspace)?;
        if speaks == Speaks::Claude {
            let folder = ai_history::claude_folder(workspace);
            return Ok(folder
                .map(|f| ai_history::claude_talks(&f))
                .unwrap_or_default());
        }
        // Asked for by a program that runs only for this.
        let peer = Peer::start(&launch, Arc::new(|_: &Peer, _| {}))?;
        let none = CancellationToken::new();
        let ask =
            |method: &str, params: Value| peer.request(method, params, Some(SETUP_TIMEOUT), &none);
        let found = if speaks == Speaks::Codex {
            ask("initialize", codex_client()).and_then(|_| {
                peer.notify("initialized", json!({}))?;
                let list = json!({ "cwd": workspace, "limit": ai_history::LISTED });
                Ok(ai_history::codex_talks(&ask("thread/list", list)?))
            })
        } else {
            ask("initialize", acp_client()).and_then(|init| {
                let can = &init["agentCapabilities"];
                if can["loadSession"] != true || can["sessionCapabilities"]["list"].is_null() {
                    return Err(Error::new("acp.history-unsupported"));
                }
                let list = ask("session/list", json!({ "cwd": workspace }))?;
                Ok(ai_history::acp_talks(&list))
            })
        };
        peer.stop();
        found
    }

    /// Starts agent `agent` in `workspace` and opens a session with it, or takes up again the
    /// conversation `resume`.
    pub fn start(
        self: &Arc<Self>,
        agent: &str,
        workspace: &Path,
        resume: Option<&str>,
    ) -> Result<Started> {
        if !self.egress.policy(Some(workspace))?.enabled {
            return Err(Error::new("ai.disabled"));
        }
        let (mut launch, speaks) = self.launch(agent, workspace)?;
        if let Some(id) = resume {
            self.history_allowed()?;
            if speaks == Speaks::Claude {
                if !ai_history::is_id(id) {
                    return Err(Error::new("acp.session-unknown"));
                }
                launch.args.extend(["--resume".into(), id.into()]);
            }
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let this: Weak<Self> = Arc::downgrade(self);
        let handler = move |peer: &Peer, incoming: Incoming| {
            if let Some(this) = this.upgrade() {
                this.receive(id, peer, incoming);
            }
        };
        let peer = Peer::start(&launch, Arc::new(handler))?;
        let live = Arc::new(Live {
            agent: agent.to_string(),
            speaks,
            turn: Mutex::default(),
            stopped: AtomicBool::new(false),
            before: Mutex::default(),
            replay: Mutex::new(resume.map(|_| Vec::new())),
            workspace: workspace.to_path_buf(),
            peer: peer.clone(),
            remote: Mutex::new(None),
            busy: AtomicBool::new(false),
            asking: Mutex::new(HashMap::new()),
            next_ask: AtomicU64::new(1),
            undos: Mutex::new(Vec::new()),
            controls: Mutex::default(),
            models: Mutex::default(),
        });
        lock(&self.live).insert(id, Arc::clone(&live));
        let opened = match speaks {
            Speaks::Acp => self.open(agent, &live, resume),
            // It says what it is with its first turn.
            Speaks::Claude => {
                if let Some(id) = resume
                    && let Some(folder) = ai_history::claude_folder(workspace)
                {
                    *lock(&live.replay) = Some(ai_history::claude_updates(&folder, id));
                }
                // One that does not tell offers no choice.
                let told = Self::request(&live, &json!({ "subtype": "initialize" }));
                Ok(Opened {
                    models: told::models_of_claude(&told.unwrap_or_default()),
                    images: true,
                    ..Opened::default()
                })
            }
            Speaks::Codex => self.open_codex(&live, resume),
        };
        match opened {
            Ok(opened) => {
                *lock(&live.models) = opened.models;
                let chosen = self.settings.settings().get(MODELS);
                if let Some(model) = chosen.as_ref().and_then(|all| all[agent].as_str()) {
                    // One it no longer has leaves its own.
                    let _ = Self::choose(&live, model);
                }
                let models = lock(&live.models).clone();
                Ok(Started {
                    session: id,
                    agent: agent.to_string(),
                    agent_info: opened.info,
                    modes: opened.modes,
                    history: lock(&live.replay).take().unwrap_or_default(),
                    models,
                    images: opened.images,
                })
            }
            Err(error) => {
                lock(&self.live).remove(&id);
                peer.stop();
                Err(error)
            }
        }
    }

    /// Initializes the connection and makes the agent's session.
    fn open(&self, agent: &str, live: &Live, resume: Option<&str>) -> Result<Opened> {
        let none = CancellationToken::new();
        let init = live
            .peer
            .request("initialize", acp_client(), Some(SETUP_TIMEOUT), &none)?;
        let version = init["protocolVersion"].as_u64().unwrap_or(0);
        if version != acp::PROTOCOL_VERSION {
            return Err(Error::new("acp.version-unsupported").with("version", version));
        }
        let mut session = json!({ "cwd": live.workspace, "mcpServers": [] });
        let method = match resume {
            Some(id) => {
                session["sessionId"] = id.into();
                "session/load"
            }
            None => "session/new",
        };
        let made = live
            .peer
            .request(method, session, Some(SETUP_TIMEOUT), &none);
        let made = match made {
            Ok(made) => made,
            Err(error) if error.param("code").map(ToString::to_string) == Some("-32000".into()) => {
                return Err(Error::new("acp.auth-required").with("agent", agent));
            }
            Err(error) => return Err(error),
        };
        let remote = made["sessionId"]
            .as_str()
            .or(resume)
            .ok_or_else(|| Error::new("acp.error").with("reason", "no session id"))?;
        *lock(&live.remote) = Some(remote.to_string());
        Ok(Opened {
            info: init["agentInfo"].clone(),
            modes: made["modes"].clone(),
            models: told::models_of_acp(&made),
            images: init["agentCapabilities"]["promptCapabilities"]["image"] == true,
        })
    }

    /// Initializes Codex's app server and starts a thread, with the user's own configuration.
    fn open_codex(&self, live: &Live, resume: Option<&str>) -> Result<Opened> {
        let none = CancellationToken::new();
        let ask = |method: &str, params: Value| {
            live.peer
                .request(method, params, Some(SETUP_TIMEOUT), &none)
        };
        ask("initialize", codex_client())?;
        live.peer.notify("initialized", json!({}))?;
        let account = ask("account/read", json!({}))?;
        if account["requiresOpenaiAuth"] == true && account["account"].is_null() {
            return Err(Error::new("acp.auth-required").with("agent", "Codex"));
        }
        let mut start = json!({ "cwd": live.workspace });
        if !self.may_edit(&live.workspace)? {
            start["sandbox"] = "read-only".into();
            start["approvalPolicy"] = "never".into();
        }
        let made = match resume {
            Some(id) => {
                start["threadId"] = id.into();
                ask("thread/resume", start)?
            }
            None => ask("thread/start", start)?,
        };
        if resume.is_some() {
            *lock(&live.replay) = Some(ai_history::codex_updates(&made["thread"]));
        }
        let thread = made["thread"]["id"]
            .as_str()
            .ok_or_else(|| Error::new("acp.error").with("reason", "no thread id"))?;
        *lock(&live.remote) = Some(thread.to_string());
        let list = live
            .peer
            .request("model/list", json!({}), Some(ASIDE_TIMEOUT), &none);
        Ok(Opened {
            models: told::models_of_codex(&list.unwrap_or_default(), &made["model"]),
            images: true,
            ..Opened::default()
        })
    }

    /// Asks Claude Code something of its program, and waits for the answer.
    fn request(live: &Live, request: &Value) -> Result<Value> {
        let id = format!("ask-{}", live.next_ask.fetch_add(1, Ordering::Relaxed));
        let (tell, told) = mpsc::channel();
        lock(&live.controls).insert(id.clone(), tell);
        live.peer.write(&json!({
            "type": "control_request", "request_id": id, "request": request,
        }))?;
        let answer = told.recv_timeout(ASIDE_TIMEOUT);
        lock(&live.controls).remove(&id);
        let answer = answer
            .map_err(|_| Error::new("acp.timeout").with("seconds", ASIDE_TIMEOUT.as_secs()))?;
        if answer["subtype"] == "success" {
            return Ok(answer["response"].clone());
        }
        let reason = answer["error"].as_str().unwrap_or("no answer");
        Err(Error::new("acp.error").with("reason", reason))
    }

    /// Has the session `live` go on with `model`, one of those it offers.
    fn choose(live: &Live, model: &str) -> Result<()> {
        let (current, option) = {
            let models = lock(&live.models);
            if !models.list.iter().any(|one| one.id == model) {
                return Err(Error::new("acp.model-unknown").with("model", model));
            }
            (models.current.clone(), models.option.clone())
        };
        if current.as_deref() == Some(model) {
            return Ok(());
        }
        let remote = lock(&live.remote).clone().unwrap_or_default();
        match (live.speaks, option) {
            (Speaks::Claude, _) => {
                Self::request(live, &json!({ "subtype": "set_model", "model": model }))?;
            }
            // It goes along with each turn.
            (Speaks::Codex, _) => {}
            (Speaks::Acp, option) => {
                let (method, params) = match option {
                    Some(option) => (
                        "session/set_config_option",
                        json!({ "sessionId": remote, "configId": option, "value": model }),
                    ),
                    None => (
                        "session/set_model",
                        json!({ "sessionId": remote, "modelId": model }),
                    ),
                };
                let none = CancellationToken::new();
                live.peer
                    .request(method, params, Some(ASIDE_TIMEOUT), &none)?;
            }
        }
        lock(&live.models).current = Some(model.to_string());
        Ok(())
    }

    /// Has session `id` go on with `model`, and those to come with its agent start with it.
    /// Errors: `acp.model-unknown` (`model`).
    pub fn set_model(&self, id: u64, model: &str) -> Result<()> {
        let live = self.session(id)?;
        Self::choose(&live, model)?;
        let mut chosen = self.settings.settings().get(MODELS).unwrap_or_default();
        if !chosen.is_object() {
            chosen = json!({});
        }
        chosen[&live.agent] = model.into();
        self.settings.set(MODELS, chosen)
    }

    fn spent(&self, id: u64, spent: Option<Spent>) {
        if let Some(spent) = spent {
            self.listeners
                .notify("aiAcp/usage", json!({ "session": id, "usage": spent }));
        }
    }

    /// Tells the window that the turn of session `id` is over.
    fn finish(&self, id: u64, live: &Live, done: Done) {
        if !live.busy.swap(false, Ordering::SeqCst) {
            return;
        }
        lock(&live.asking).clear();
        lock(&live.before).clear();
        *lock(&live.turn) = None;
        let done = match done {
            // What a stopped turn says of itself is no error to show.
            _ if live.stopped.load(Ordering::SeqCst) => {
                json!({ "session": id, "stopReason": "cancelled" })
            }
            Done::Stopped(reason) => json!({ "session": id, "stopReason": reason }),
            Done::Failed(reason) => {
                json!({ "session": id, "error": Error::new("acp.error").with("reason", reason) })
            }
        };
        self.listeners.notify("aiAcp/done", done);
    }

    /// Sends the user's `text` with `images` to session `id`; what the agent does comes as events, and
    /// `aiAcp/done` when its turn ends.
    pub fn prompt(self: &Arc<Self>, id: u64, text: &str, images: &[Picture]) -> Result<()> {
        crate::ai_agent::fit(images)?;
        let live = self.session(id)?;
        if live.busy.swap(true, Ordering::SeqCst) {
            return Err(Error::new("acp.busy"));
        }
        live.stopped.store(false, Ordering::SeqCst);
        let remote = lock(&live.remote).clone().unwrap_or_default();
        let content = told::content(live.speaks, text, images);
        let sent = match live.speaks {
            Speaks::Acp => Ok(()),
            Speaks::Claude => live.peer.write(&json!({
                "type": "user",
                "message": { "role": "user", "content": content },
                "parent_tool_use_id": null,
                "session_id": "",
            })),
            Speaks::Codex => live
                .peer
                .request(
                    "turn/start",
                    json!({
                        "threadId": remote,
                        "input": content,
                        "model": lock(&live.models).current,
                    }),
                    Some(SETUP_TIMEOUT),
                    &CancellationToken::new(),
                )
                .map(|started| {
                    let turn = started["turn"]["id"].as_str().map(ToString::to_string);
                    // One already over has cleared it.
                    if live.busy.load(Ordering::SeqCst) {
                        *lock(&live.turn) = turn;
                    }
                }),
        };
        if let Err(error) = sent {
            live.busy.store(false, Ordering::SeqCst);
            return Err(error);
        }
        if live.speaks != Speaks::Acp {
            return Ok(());
        }
        let this = Arc::clone(self);
        std::thread::Builder::new()
            .name("acp-prompt".into())
            .spawn(move || {
                // The agent ends its turn itself, also when it is cancelled.
                let answer = live.peer.request(
                    "session/prompt",
                    json!({ "sessionId": remote, "prompt": content }),
                    None,
                    &CancellationToken::new(),
                );
                live.busy.store(false, Ordering::SeqCst);
                let done = match answer {
                    Ok(answer) => json!({ "session": id, "stopReason": answer["stopReason"] }),
                    Err(error) => json!({ "session": id, "error": error }),
                };
                this.listeners.notify("aiAcp/done", done);
            })
            .map_err(|e| Error::new("acp.io").with("reason", e.to_string()))?;
        Ok(())
    }

    /// Asks session `id` to stop its turn; the calls waiting for the user are cancelled.
    pub fn cancel(&self, id: u64) -> Result<()> {
        let live = self.session(id)?;
        live.stopped.store(true, Ordering::SeqCst);
        let asking: Vec<Asked> = lock(&live.asking).drain().map(|(_, asked)| asked).collect();
        for asked in asking {
            Self::reply(&live, asked, None);
        }
        let remote = lock(&live.remote).clone().unwrap_or_default();
        match live.speaks {
            Speaks::Acp => live
                .peer
                .notify("session/cancel", json!({ "sessionId": remote })),
            Speaks::Claude => live.peer.write(&json!({
                "type": "control_request",
                "request_id": format!("stop-{}", live.next_ask.fetch_add(1, Ordering::Relaxed)),
                "request": { "subtype": "interrupt" },
            })),
            Speaks::Codex => {
                let Some(turn) = lock(&live.turn).clone() else {
                    return Ok(());
                };
                live.peer
                    .request(
                        "turn/interrupt",
                        json!({ "threadId": remote, "turnId": turn }),
                        Some(SETUP_TIMEOUT),
                        &CancellationToken::new(),
                    )
                    .map(|_| ())
            }
        }
    }

    /// Answers permission request `request` of session `id` with option `option`, or
    /// cancels it.
    pub fn answer(&self, id: u64, request: &str, option: Option<&str>) -> Result<()> {
        let live = self.session(id)?;
        let pending = lock(&live.asking).remove(request);
        if let Some(pending) = pending {
            Self::reply(&live, pending, option);
        }
        Ok(())
    }

    /// Answers the questions of `request` in session `id`: a list for each, empty when skipped.
    pub fn say(&self, id: u64, request: &str, answers: &[Vec<String>]) -> Result<()> {
        let live = self.session(id)?;
        let Some(asked) = lock(&live.asking).remove(request) else {
            return Ok(());
        };
        if live.speaks == Speaks::Codex {
            let given = ai_questions::to_codex(&asked.input, answers);
            live.peer.respond(asked.request, Ok(given));
        } else if answers.iter().all(Vec::is_empty) {
            Self::control(
                &live,
                &asked.request,
                &json!({
                    "behavior": "deny",
                    "message": "The user skipped the questions: decide yourself, and say what you assumed.",
                }),
            );
        } else {
            let input = ai_questions::to_claude(&asked.input, answers);
            let given = json!({ "behavior": "allow", "updatedInput": input });
            Self::control(&live, &asked.request, &given);
        }
        Ok(())
    }

    /// Answers a control request of Claude Code.
    fn control(live: &Live, request: &Value, response: &Value) {
        let _ = live.peer.write(&json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": request, "response": response },
        }));
    }

    /// Puts `questions` to the user.
    fn question(&self, session: u64, live: &Live, asked: Asked, questions: &[Question]) {
        let key = format!("p{}", live.next_ask.fetch_add(1, Ordering::Relaxed));
        lock(&live.asking).insert(key.clone(), asked);
        self.listeners.notify(
            "aiAcp/permission",
            json!({ "session": session, "request": key, "toolCall": {}, "options": [], "questions": questions }),
        );
    }

    /// Answers what was asked with `option`, or that nothing was chosen.
    fn reply(live: &Live, asked: Asked, option: Option<&str>) {
        let result = match live.speaks {
            Speaks::Acp => json!({ "outcome": match option {
                Some(option) => json!({ "outcome": "selected", "optionId": option }),
                None => json!({ "outcome": "cancelled" }),
            } }),
            Speaks::Codex => json!({ "decision": match option {
                Some("allow_once") => "accept",
                Some("allow_always") => "acceptForSession",
                Some(_) => "decline",
                None => "cancel",
            } }),
            Speaks::Claude => {
                let response = match option {
                    Some("allow_once") => {
                        json!({ "behavior": "allow", "updatedInput": asked.input })
                    }
                    Some("allow_always") => json!({
                        "behavior": "allow",
                        "updatedInput": asked.input,
                        "updatedPermissions": asked.rules,
                    }),
                    _ => json!({ "behavior": "deny", "message": "The user does not allow this." }),
                };
                let _ = live.peer.write(&json!({
                    "type": "control_response",
                    "response": {
                        "subtype": "success", "request_id": asked.request, "response": response
                    },
                }));
                return;
            }
        };
        live.peer.respond(asked.request, Ok(result));
    }

    /// Asks the user whether the call `id` that is called `title` may go on.
    fn ask(&self, session: u64, live: &Live, id: &Value, title: &str, asked: Asked) {
        let mut options = vec![json!({ "optionId": "allow_once", "kind": "allow_once" })];
        if live.speaks == Speaks::Codex || asked.rules.as_array().is_some_and(|r| !r.is_empty()) {
            options.push(json!({ "optionId": "allow_always", "kind": "allow_always" }));
        }
        options.push(json!({ "optionId": "reject_once", "kind": "reject_once" }));
        let call = json!({ "toolCallId": id, "title": title });
        self.put(session, live, asked, &call, &json!(options));
    }

    fn put(&self, session: u64, live: &Live, asked: Asked, call: &Value, options: &Value) {
        let key = format!("p{}", live.next_ask.fetch_add(1, Ordering::Relaxed));
        lock(&live.asking).insert(key.clone(), asked);
        self.listeners.notify(
            "aiAcp/permission",
            json!({ "session": session, "request": key, "toolCall": call, "options": options }),
        );
    }

    /// Keeps what the files call `call` is about to change are now.
    fn keep(live: &Live, call: &str, paths: &[&str]) {
        let kept = paths.iter().filter_map(|path| {
            let path = live.workspace.join(path);
            let (file, relative) = inside(&live.workspace, &path)?;
            let text = std::fs::read_to_string(&file).ok();
            Some(Before {
                other: text.is_none() && file.exists(),
                file,
                relative,
                text,
            })
        });
        lock(&live.before)
            .entry(call.to_string())
            .or_insert_with(|| kept.collect());
    }

    /// Notes what call `call`, now over, changed in the files it was to change.
    fn note(&self, id: u64, live: &Live, call: &str, failed: bool) {
        for before in lock(&live.before).remove(call).unwrap_or_default() {
            let after = std::fs::read_to_string(&before.file).ok();
            let same = after == before.text;
            if same && !before.other && (failed || before.text.is_none()) {
                continue;
            }
            // The same after a change: it was made before the file could be read.
            let undo = (!before.other && !same)
                .then(|| Undo::replaced(before.file.clone(), before.text, after))
                .flatten();
            let kept = undo.is_some();
            lock(&live.undos).extend(undo);
            self.listeners.notify(
                "aiAcp/changed",
                json!({ "session": id, "path": before.relative, "kept": kept }),
            );
        }
    }

    fn told(&self, id: u64, updates: impl IntoIterator<Item = Value>) {
        for update in updates {
            self.listeners
                .notify("aiAcp/update", json!({ "session": id, "update": update }));
        }
    }

    /// A line of Claude Code.
    fn claude(&self, id: u64, live: &Live, message: &Value) {
        if message["type"] == "control_response" {
            let answer = &message["response"];
            let asked = answer["request_id"].as_str().unwrap_or_default();
            if let Some(tell) = lock(&live.controls).remove(asked) {
                let _ = tell.send(answer.clone());
            }
            return;
        }
        let request = &message["request"];
        if message["type"] == "control_request" {
            if request["subtype"] != "can_use_tool" {
                let _ = live.peer.write(&json!({
                    "type": "control_response",
                    "response": {
                        "subtype": "error", "request_id": message["request_id"],
                        "error": "not offered"
                    },
                }));
                return;
            }
            if request["tool_name"] == ai_questions::CLAUDE {
                let questions = ai_questions::of_claude(&request["input"]);
                let asked = Asked {
                    request: message["request_id"].clone(),
                    input: request["input"].clone(),
                    rules: Value::Null,
                };
                self.question(id, live, asked, &questions);
                return;
            }
            let title = ai_claude::title(
                request["tool_name"].as_str().unwrap_or_default(),
                &request["input"],
            );
            let asked = Asked {
                request: message["request_id"].clone(),
                input: request["input"].clone(),
                rules: request["permission_suggestions"].clone(),
            };
            self.ask(id, live, &request["tool_use_id"], &title, asked);
            return;
        }
        for (call, name, input) in ai_claude::calls(message) {
            if let Some(path) = ai_claude::edited(name, input) {
                Self::keep(live, call, &[path]);
            }
        }
        self.told(id, ai_claude::updates(message));
        for (call, failed, _) in ai_claude::results(message) {
            self.note(id, live, call, failed);
        }
        if let Some(done) = ai_claude::done(message) {
            self.spent(id, told::spent_of_claude(message));
            self.finish(id, live, done);
        }
    }

    /// A notification of Codex.
    fn codex(&self, id: u64, live: &Live, method: &str, params: &Value) {
        if method == "thread/tokenUsage/updated" {
            self.spent(id, told::spent_of_codex(params));
            return;
        }
        let item = &params["item"];
        let call = item["id"].as_str().unwrap_or_default();
        let files = ai_codex::edited(item);
        if method == "item/started" && !files.is_empty() {
            Self::keep(live, call, &files);
        }
        self.told(id, ai_codex::update(method, params));
        if method == "item/completed" {
            self.note(id, live, call, item["status"] != "completed");
        }
        if method == "turn/completed" {
            self.finish(id, live, ai_codex::done(&params["turn"]));
        }
    }

    /// Takes back every file change of session `id`, the latest first. Answers how many.
    pub fn undo(&self, id: u64) -> Result<usize> {
        let live = self.session(id)?;
        let files = self
            .files
            .get()
            .ok_or_else(|| Error::new("ai.tool-unavailable"))?;
        let mut undos = lock(&live.undos);
        let mut count = 0;
        while let Some(undo) = undos.pop() {
            if let Err(error) = (files.undo)(&undo) {
                undos.push(undo);
                return Err(error);
            }
            count += 1;
        }
        Ok(count)
    }

    /// Ends session `id`: its program stops.
    pub fn stop(&self, id: u64) {
        if let Some(live) = lock(&self.live).remove(&id) {
            live.peer.stop();
        }
    }

    fn receive(&self, id: u64, peer: &Peer, incoming: Incoming) {
        let Ok(live) = self.session(id) else {
            if let Incoming::Request { id, .. } = incoming {
                peer.respond(id, Err((acp::NOT_FOUND, "no session".into())));
            }
            return;
        };
        match incoming {
            Incoming::Notification { method, params } => {
                if live.speaks == Speaks::Codex {
                    self.codex(id, &live, &method, &params);
                } else if method == "session/update" {
                    if let Some(spent) = told::spent_of_acp(&params["update"]) {
                        self.spent(id, Some(spent));
                        return;
                    }
                    if let Some(replay) = lock(&live.replay).as_mut() {
                        replay.push(params["update"].clone());
                        return;
                    }
                    self.listeners.notify(
                        "aiAcp/update",
                        json!({ "session": id, "update": params["update"] }),
                    );
                }
            }
            Incoming::Other(message) => {
                if live.speaks == Speaks::Claude {
                    self.claude(id, &live, &message);
                }
            }
            Incoming::Request {
                id: request,
                method,
                params,
            } => match method.as_str() {
                "item/commandExecution/requestApproval" | "item/fileChange/requestApproval"
                    if live.speaks == Speaks::Codex =>
                {
                    let call = params["itemId"].as_str().unwrap_or_default();
                    let files: Vec<String> = lock(&live.before)
                        .get(call)
                        .into_iter()
                        .flatten()
                        .map(|before| before.relative.clone())
                        .collect();
                    let title = match params["command"].as_str() {
                        Some(command) => command.to_string(),
                        None if files.is_empty() => {
                            params["reason"].as_str().unwrap_or_default().to_string()
                        }
                        None => files.join(", "),
                    };
                    let asked = Asked {
                        request,
                        input: Value::Null,
                        rules: Value::Null,
                    };
                    self.ask(id, &live, &params["itemId"], &title, asked);
                }
                "item/tool/requestUserInput" if live.speaks == Speaks::Codex => {
                    let questions = ai_questions::of_codex(&params);
                    let asked = Asked {
                        request,
                        input: params,
                        rules: Value::Null,
                    };
                    self.question(id, &live, asked, &questions);
                }
                "session/request_permission" => {
                    let asked = Asked {
                        request,
                        input: Value::Null,
                        rules: Value::Null,
                    };
                    self.put(id, &live, asked, &params["toolCall"], &params["options"]);
                }
                "fs/read_text_file" => {
                    let answer = self.read(&live, params).map_err(|e| rpc_error(&e));
                    peer.respond(request, answer);
                }
                "fs/write_text_file" => {
                    let answer = self.write(id, &live, params).map_err(|e| rpc_error(&e));
                    peer.respond(request, answer);
                }
                _ => peer.respond(
                    request,
                    Err((acp::METHOD_NOT_FOUND, format!("{method} is not offered"))),
                ),
            },
            Incoming::Closed => {
                lock(&self.live).remove(&id);
                lock(&live.controls).clear();
                self.listeners.notify(
                    "aiAcp/closed",
                    json!({ "session": id, "agent": live.agent }),
                );
            }
        }
    }

    /// The file `path` names, inside the workspace and not kept home by the ignore rules.
    fn file(live: &Live, path: &Path) -> Result<(PathBuf, String)> {
        let (file, relative) = inside(&live.workspace, path).ok_or_else(|| {
            Error::new("ai.tool-path-outside").with("path", path.display().to_string())
        })?;
        let ignore = Egress::ignore(&live.workspace);
        if ignore.ignores(&relative) {
            return Err(Error::new("ai.policy-blocked").with("path", relative));
        }
        match place(&live.workspace, &file) {
            Place::Outside(_) => Err(Error::new("ai.tool-path-outside").with("path", relative)),
            Place::Inside(real) if ignore.ignores(&real) => {
                Err(Error::new("ai.policy-blocked").with("path", relative))
            }
            Place::Inside(_) => Ok((file, relative)),
        }
    }

    fn read(&self, live: &Live, params: Value) -> Result<Value> {
        let params: ReadParams = serde_json::from_value(params)
            .map_err(|e| Error::new("acp.params-invalid").with("reason", e.to_string()))?;
        let (file, relative) = Self::file(live, &params.path)?;
        let text = self
            .files
            .get()
            .and_then(|files| (files.read)(&file))
            .ok_or_else(|| Error::new("acp.not-found").with("path", relative))?;
        Ok(json!({ "content": acp::lines_of(&text, params.line, params.limit) }))
    }

    fn write(&self, id: u64, live: &Live, params: Value) -> Result<Value> {
        let params: WriteParams = serde_json::from_value(params)
            .map_err(|e| Error::new("acp.params-invalid").with("reason", e.to_string()))?;
        if self.egress.policy(Some(&live.workspace))?.agent_mode < AgentMode::Edit {
            return Err(Error::new("ai.mode-not-allowed"));
        }
        let (file, relative) = Self::file(live, &params.path)?;
        protected(&live.workspace, &file, &relative)?;
        let files = self
            .files
            .get()
            .ok_or_else(|| Error::new("ai.tool-unavailable"))?;
        let operation = match (files.read)(&file) {
            Some(before) if file.exists() => {
                if before == params.content {
                    return Ok(json!({}));
                }
                Operation::Edit {
                    edits: vec![TextChange {
                        id: String::new(),
                        start: 0,
                        end: before.len(),
                        old: Some(before),
                        text: params.content,
                        category: devforge_refactor::Category::default(),
                    }],
                }
            }
            _ => Operation::Create {
                text: params.content,
            },
        };
        let undo = (files.apply)(ChangeSet {
            title: "ai.acp.changeTitle".into(),
            changes: vec![FileChange {
                id: String::new(),
                path: file,
                operation,
            }],
            ..ChangeSet::default()
        })?;
        lock(&live.undos).push(undo);
        self.listeners.notify(
            "aiAcp/changed",
            json!({ "session": id, "path": relative, "kept": true }),
        );
        Ok(json!({}))
    }
}

#[derive(Debug, Deserialize)]
struct StartParams {
    agent: String,
    workspace: PathBuf,
    #[serde(default)]
    resume: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PromptParams {
    session: u64,
    text: String,
    #[serde(default)]
    images: Vec<Picture>,
}

#[derive(Debug, Deserialize)]
struct ModelParams {
    session: u64,
    model: String,
}

#[derive(Debug, Deserialize)]
struct SessionParams {
    session: u64,
}

#[derive(Debug, Deserialize)]
struct AnswerParams {
    session: u64,
    request: String,
    #[serde(default)]
    option: Option<String>,
    /// To questions, instead.
    #[serde(default)]
    answers: Option<Vec<Vec<String>>>,
}

/// The `aiAcp/*` routes.
pub fn serve(agents: &Arc<ExternalAgents>, router: &mut Router) -> Result<()> {
    let this = Arc::clone(agents);
    router.request("aiAcp/agents", move |_params, _context| {
        to_value(&this.agents())
    })?;
    let this = Arc::clone(agents);
    router.request("aiAcp/start", move |params, _context| {
        let params: StartParams = from_value(params)?;
        to_value(&this.start(&params.agent, &params.workspace, params.resume.as_deref())?)
    })?;
    let this = Arc::clone(agents);
    router.request("aiAcp/history", move |params, _context| {
        let params: StartParams = from_value(params)?;
        to_value(&this.history(&params.agent, &params.workspace)?)
    })?;
    let this = Arc::clone(agents);
    router.request("aiAcp/prompt", move |params, _context| {
        let params: PromptParams = from_value(params)?;
        this.prompt(params.session, &params.text, &params.images)?;
        Ok(Value::Null)
    })?;
    let this = Arc::clone(agents);
    router.request("aiAcp/model", move |params, _context| {
        let params: ModelParams = from_value(params)?;
        this.set_model(params.session, &params.model)?;
        Ok(Value::Null)
    })?;
    let this = Arc::clone(agents);
    router.request("aiAcp/cancel", move |params, _context| {
        let params: SessionParams = from_value(params)?;
        this.cancel(params.session)?;
        Ok(Value::Null)
    })?;
    let this = Arc::clone(agents);
    router.request("aiAcp/answer", move |params, _context| {
        let params: AnswerParams = from_value(params)?;
        match &params.answers {
            Some(answers) => this.say(params.session, &params.request, answers)?,
            None => this.answer(params.session, &params.request, params.option.as_deref())?,
        }
        Ok(Value::Null)
    })?;
    let this = Arc::clone(agents);
    router.request("aiAcp/undo", move |params, _context| {
        let params: SessionParams = from_value(params)?;
        to_value(&this.undo(params.session)?)
    })?;
    let this = Arc::clone(agents);
    router.request("aiAcp/stop", move |params, _context| {
        let params: SessionParams = from_value(params)?;
        this.stop(params.session);
        Ok(Value::Null)
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "ai_acp_test.rs"]
mod tests;
