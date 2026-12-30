//! The agent's MCP servers: their tools join the agent's, named `mcp__<server>__<tool>`, each
//! of risk `execute`, so the user approves a call unless their policy allows it.
//!
//! Servers come from the setting `ai.mcpServers`, and from the workspace's `.devforge/mcp.json`
//! (`{"servers": {…}}` or `{"mcpServers": {…}}`) once the user trusted the workspace's AI policy:
//! a cloned repository must not start programs. A server is `{command, args?, env?, cwd?}`
//! (a program spoken to over its standard input and output, started in the workspace) or
//! `{url, headers?}` (HTTP); `disabled: true` leaves it out. `${env:NAME}` and
//! `${workspaceFolder}` in its strings are filled in, so tokens stay out of the file.
//!
//! A server is connected when a run first needs it, and stays connected while its setup is the
//! same; one that failed is tried again after a while, or at once on `aiMcp/restart`, and one
//! that ended is started again. What a server offers is listed again once it says it changed,
//! or, over HTTP, where that is not always heard, after a while.
//!
//! Errors: `mcp.config-invalid` (`server`, `reason`), `mcp.tool-error` (`server`, `reason`), and
//! those of [`crate::mcp`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_ai::{Risk, ToolDef, ToolSpec};
use devforge_base::{CancellationToken, Error, Result};
use devforge_protocol::Router;
use devforge_settings::SecretStore;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai_egress::Egress;
use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx};
use crate::mcp::{
    Answered, Client, Http, Launch, McpPrompt, McpResource, McpTool, Post, StdioServer,
};
use crate::mcp_oauth::{OauthConfig, SignIns, Told};
use crate::settings::SettingsService;

pub const SERVERS: &str = "ai.mcpServers";
/// Whether the model is told only the names of the servers' tools and looks up those it needs:
/// `always`, `never`, or else when they would take more than [`ROOM`].
pub const ON_DEMAND: &str = "ai.toolsOnDemand";
/// The tokens the servers' tools may take in every request before only their names go along.
const ROOM: u64 = 4000;
pub const PROJECT_FILE: &str = ".devforge/mcp.json";
/// How long a server that failed to connect is left before it is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(120);
/// How long what an HTTP server offers is taken for unchanged.
const LISTED_FOR: Duration = Duration::from_secs(60);
/// How long a tool may take.
const CALL_TIMEOUT: Duration = Duration::from_secs(300);
/// The most of an HTTP answer read.
const HTTP_LIMIT: u64 = 8 * 1024 * 1024;

/// How to reach a server, as the user wrote it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub oauth: OauthConfig,
    #[serde(default)]
    pub disabled: bool,
}

/// Where a server's setup came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    Settings,
    Project,
}

/// A server, its setup filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub origin: Origin,
    pub config: ServerConfig,
}

/// `text` with `${env:NAME}` and `${workspaceFolder}` filled in; an unknown variable is left.
pub fn fill_in(text: &str, root: &Path, env: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("${") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[at..]);
            return out;
        };
        let name = &after[..end];
        let value = if name == "workspaceFolder" {
            Some(root.to_string_lossy().into_owned())
        } else {
            name.strip_prefix("env:").and_then(env)
        };
        match value {
            Some(value) => out.push_str(&value),
            None => out.push_str(&rest[at..at + 2 + end + 1]),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

impl ServerConfig {
    fn filled(&self, root: &Path, env: &dyn Fn(&str) -> Option<String>) -> Self {
        let fill = |text: &String| fill_in(text, root, env);
        let fill_map = |map: &BTreeMap<String, String>| {
            map.iter().map(|(k, v)| (k.clone(), fill(v))).collect()
        };
        Self {
            command: self.command.as_ref().map(fill),
            args: self.args.iter().map(fill).collect(),
            env: fill_map(&self.env),
            cwd: self.cwd.as_ref().map(fill),
            url: self.url.as_ref().map(fill),
            headers: fill_map(&self.headers),
            oauth: self.oauth.clone(),
            disabled: self.disabled,
        }
    }

    /// The address of a server users can sign in to: one that is not sent a token already.
    fn signs_in(&self) -> Option<&str> {
        let named = |name: &String| name.eq_ignore_ascii_case("authorization");
        let own = self.command.is_some() || self.headers.keys().any(named);
        self.url.as_deref().filter(|_| !own)
    }
}

/// The servers of `map` (a name to its setup), in name order; a bad one is an error of its own.
pub fn parse_servers(map: &Value, origin: Origin) -> Vec<Result<Server>> {
    let Some(map) = map.as_object() else {
        return Vec::new();
    };
    let mut servers: Vec<Result<Server>> = map
        .iter()
        .map(|(name, value)| {
            let invalid = |reason: String| {
                Error::new("mcp.config-invalid")
                    .with("server", name.clone())
                    .with("reason", reason)
            };
            if name.is_empty()
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                return Err(invalid(
                    "a name has only letters, digits, - and _".to_string(),
                ));
            }
            let config: ServerConfig =
                serde_json::from_value(value.clone()).map_err(|e| invalid(e.to_string()))?;
            match (&config.command, &config.url) {
                (Some(_), None) | (None, Some(_)) => Ok(Server {
                    name: name.clone(),
                    origin,
                    config,
                }),
                _ => Err(invalid("give either command or url".to_string())),
            }
        })
        .collect();
    servers.sort_by(|a, b| match (a, b) {
        (Ok(a), Ok(b)) => a.name.cmp(&b.name),
        _ => std::cmp::Ordering::Equal,
    });
    servers
}

/// The servers of a project's `mcp.json` text.
pub fn parse_project(text: &str) -> Vec<Result<Server>> {
    match serde_json::from_str::<Value>(text) {
        Ok(file) => {
            let map = file.get("servers").or_else(|| file.get("mcpServers"));
            map.map(|map| parse_servers(map, Origin::Project))
                .unwrap_or_default()
        }
        Err(error) => vec![Err(Error::new("mcp.config-invalid")
            .with("server", PROJECT_FILE)
            .with("reason", error.to_string()))],
    }
}

/// A tool's name for the model: `mcp__<server>__<tool>`, in the letters models accept, at most
/// 64 of them.
pub fn tool_name(server: &str, tool: &str) -> String {
    let clean = |text: &str| -> String {
        text.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    let mut name = format!("mcp__{}__{}", clean(server), clean(tool));
    name.truncate(64);
    name
}

/// What became of a server.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum State {
    Connected {
        server: Option<String>,
        tools: Vec<String>,
        resources: usize,
        prompts: usize,
    },
    Failed {
        error: Value,
    },
    Disabled,
    /// Not needed yet.
    Idle,
}

/// A server for the page that lists them.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub name: String,
    pub origin: Origin,
    pub kind: &'static str,
    /// Whether the user signed in to it.
    pub signed_in: bool,
    #[serde(flatten)]
    pub state: State,
}

/// What a server offers.
#[derive(Debug, Clone)]
pub(crate) struct Lists {
    pub tools: Vec<McpTool>,
    pub resources: Vec<McpResource>,
    pub prompts: Vec<McpPrompt>,
    at: Instant,
}

impl Lists {
    fn of(client: &Client) -> Result<Self> {
        Ok(Self {
            tools: client.tools()?,
            // Tools are what a server is there for: they work also when these cannot be listed.
            resources: client.resources().unwrap_or_default(),
            prompts: client.prompts().unwrap_or_default(),
            at: Instant::now(),
        })
    }
}

pub(crate) struct Connected {
    pub client: Client,
    http: bool,
    lists: Mutex<Lists>,
}

impl Connected {
    /// What the server offers now.
    pub fn lists(&self) -> Lists {
        let mut lists = lock(&self.lists);
        let old = self.http && lists.at.elapsed() > LISTED_FOR;
        if self.client.changed() || old {
            match Lists::of(&self.client) {
                Ok(now) => *lists = now,
                Err(error) => tracing::warn!(%error, "what an MCP server offers was not listed"),
            }
        }
        lists.clone()
    }
}

enum Slot {
    Connected(Arc<Connected>),
    Failed(Error, Instant),
}

/// A server's connection, kept for its setup.
struct Kept {
    config: ServerConfig,
    slot: Arc<Mutex<Option<Slot>>>,
}

type HttpSend = dyn Fn(&Post) -> Result<Answered> + Send + Sync;

/// The MCP servers of each workspace.
pub struct McpServers {
    settings: Arc<SettingsService>,
    egress: Arc<Egress>,
    send: Arc<HttpSend>,
    signs: Arc<SignIns>,
    /// Ends the sign-in under way.
    signing: Mutex<CancellationToken>,
    kept: Mutex<HashMap<(PathBuf, String), Kept>>,
}

impl std::fmt::Debug for McpServers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpServers").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn system_env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

impl McpServers {
    /// `send` sends an HTTP request through the user's network setup; `secrets` keeps sign-ins.
    pub fn new(
        settings: Arc<SettingsService>,
        egress: Arc<Egress>,
        secrets: Arc<dyn SecretStore>,
        send: impl Fn(&Post) -> Result<Answered> + Send + Sync + 'static,
    ) -> Self {
        let send: Arc<HttpSend> = Arc::new(send);
        Self {
            settings,
            egress,
            signs: Arc::new(SignIns::new(secrets, Arc::clone(&send))),
            signing: Mutex::default(),
            send,
            kept: Mutex::new(HashMap::new()),
        }
    }

    /// The servers of `root`: the user's, then the project's of other names (the project's only
    /// when its policy is trusted), each or why it cannot be used.
    pub fn servers(&self, root: &Path) -> Vec<Result<Server>> {
        let user = self
            .settings
            .values(&[SERVERS.to_string()])
            .remove(SERVERS)
            .unwrap_or(Value::Null);
        let mut servers = parse_servers(&user, Origin::Settings);
        if self.egress.trusted(root).unwrap_or(false)
            && let Ok(text) = std::fs::read_to_string(root.join(PROJECT_FILE))
        {
            let taken: Vec<String> = servers
                .iter()
                .filter_map(|s| s.as_ref().ok().map(|s| s.name.clone()))
                .collect();
            servers.extend(
                parse_project(&text)
                    .into_iter()
                    .filter(|s| !matches!(s, Ok(s) if taken.contains(&s.name))),
            );
        }
        servers
    }

    fn connect(&self, root: &Path, config: &ServerConfig) -> Result<Connected> {
        let transport: Box<dyn crate::mcp::Transport> = match (&config.command, &config.url) {
            (Some(command), _) => Box::new(StdioServer::start(&Launch {
                command: command.clone(),
                args: config.args.clone(),
                env: config.env.clone(),
                cwd: Some(
                    config
                        .cwd
                        .as_ref()
                        .map_or_else(|| root.to_path_buf(), |cwd| root.join(cwd)),
                ),
            })?),
            (None, Some(url)) => {
                let send = Arc::clone(&self.send);
                let signs = Arc::clone(&self.signs);
                let signs_in = config.signs_in().map(str::to_string);
                Box::new(Http::new(
                    url.clone(),
                    config
                        .headers
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                    move |post| match &signs_in {
                        Some(url) => signed(&signs, url, &*send, post),
                        None => send(post),
                    },
                ))
            }
            (None, None) => return Err(Error::new("mcp.config-invalid")),
        };
        let client = Client::connect(transport)?;
        let lists = Mutex::new(Lists::of(&client)?);
        Ok(Connected {
            client,
            http: config.url.is_some(),
            lists,
        })
    }

    /// `server` of `root`, connected; `force` tries again one that failed.
    fn connected(&self, root: &Path, server: &Server, force: bool) -> Result<Arc<Connected>> {
        let config = server.config.filled(root, &system_env);
        let slot = {
            let mut kept = lock(&self.kept);
            let key = (root.to_path_buf(), server.name.clone());
            match kept.get(&key) {
                Some(found) if found.config == config => Arc::clone(&found.slot),
                _ => {
                    let slot = Arc::new(Mutex::new(None));
                    kept.insert(
                        key,
                        Kept {
                            config: config.clone(),
                            slot: Arc::clone(&slot),
                        },
                    );
                    slot
                }
            }
        };
        // Only this server waits while it connects.
        let mut slot = lock(&slot);
        match &*slot {
            Some(Slot::Connected(connected)) if !connected.client.ended() => {
                return Ok(Arc::clone(connected));
            }
            Some(Slot::Failed(error, at)) if !force && at.elapsed() < RETRY_AFTER => {
                return Err(error.clone());
            }
            _ => {}
        }
        match self.connect(root, &config) {
            Ok(connected) => {
                let connected = Arc::new(connected);
                *slot = Some(Slot::Connected(Arc::clone(&connected)));
                Ok(connected)
            }
            Err(error) => {
                tracing::warn!(server = server.name, %error, "an MCP server could not be reached");
                *slot = Some(Slot::Failed(error.clone(), Instant::now()));
                Err(error)
            }
        }
    }

    /// The filled setup of the server `name` of `root`, which the user signs in to.
    fn signing_in(&self, root: &Path, name: &str) -> Result<(String, OauthConfig)> {
        let mut servers = self.servers(root).into_iter().flatten();
        let server = servers.find(|server| server.name == name && !server.config.disabled);
        let config = server.map(|server| server.config.filled(root, &system_env));
        let found = config.and_then(|config| {
            let url = config.signs_in()?.to_string();
            Some((url, config.oauth))
        });
        found.ok_or_else(|| {
            Error::new("mcp.config-invalid")
                .with("server", name)
                .with("reason", "no address to sign in to")
        })
    }

    /// Forgets the connections to `url`, whose user changed.
    fn leave(&self, url: &str) {
        lock(&self.kept).retain(|_, kept| kept.config.url.as_deref() != Some(url));
    }

    /// Has the user sign in to the server `name` of `root` in the browser `open` opens, then
    /// connects it. One sign-in at a time: another takes its place.
    pub fn sign_in(
        &self,
        root: &Path,
        name: &str,
        told: &Told,
        open: impl FnOnce(&str, u16) -> Result<()>,
    ) -> Result<()> {
        let (url, config) = self.signing_in(root, name)?;
        let token = CancellationToken::new();
        std::mem::replace(&mut *lock(&self.signing), token.clone()).cancel();
        self.signs.sign_in(&url, &config, told, &token, open)?;
        self.leave(&url);
        self.restart(root, Some(name));
        Ok(())
    }

    pub fn stop_sign_in(&self) {
        lock(&self.signing).cancel();
    }

    pub fn sign_out(&self, root: &Path, name: &str) -> Result<()> {
        let (url, _) = self.signing_in(root, name)?;
        self.leave(&url);
        self.signs.sign_out(&url)
    }

    /// Whether AI may be used in `root`.
    pub(crate) fn allowed(&self, root: &Path) -> bool {
        self.egress
            .policy(Some(root))
            .is_ok_and(|policy| policy.enabled)
    }

    /// Whether there may be any server.
    pub fn any(&self) -> bool {
        let set = self.settings.settings().get(SERVERS);
        let named = set.as_ref().and_then(Value::as_object);
        named.is_some_and(|all| !all.is_empty()) || !lock(&self.kept).is_empty()
    }

    /// The servers of `root` that can be reached, connecting those not yet connected.
    pub(crate) fn reached(&self, root: &Path) -> Vec<(String, Arc<Connected>)> {
        let servers = self.servers(root).into_iter().flatten();
        servers
            .filter(|server| !server.config.disabled)
            .filter_map(|server| {
                let connected = self.connected(root, &server, false).ok()?;
                Some((server.name, connected))
            })
            .collect()
    }

    /// The server `name` of `root`, connected; none when there is none.
    pub(crate) fn named(&self, root: &Path, name: &str) -> Result<Option<Arc<Connected>>> {
        let mut servers = self.servers(root).into_iter().flatten();
        let server = servers.find(|server| server.name == name && !server.config.disabled);
        server
            .map(|server| self.connected(root, &server, false))
            .transpose()
    }

    /// The tools of `root`'s servers, connecting those not yet connected; a server that cannot
    /// be reached is left out.
    pub fn tools(&self, root: &Path) -> Vec<Arc<dyn AgentTool>> {
        let mut tools: Vec<Arc<dyn AgentTool>> = Vec::new();
        for (server, connected) in self.reached(root) {
            for tool in connected.lists().tools {
                tools.push(Arc::new(ServerTool {
                    server: server.clone(),
                    tool,
                    connected: Arc::clone(&connected),
                }));
            }
        }
        tools
    }

    /// Every server of `root` and what became of it; `connect` connects those not yet asked.
    pub fn list(&self, root: &Path, connect: bool) -> Vec<ServerInfo> {
        self.servers(root)
            .into_iter()
            .map(|server| match server {
                Err(error) => ServerInfo {
                    name: error
                        .param("server")
                        .map(ToString::to_string)
                        .unwrap_or_default(),
                    origin: Origin::Settings,
                    kind: "",
                    signed_in: false,
                    state: State::Failed {
                        error: error_value(&error),
                    },
                },
                Ok(server) => {
                    let kind = if server.config.command.is_some() {
                        "stdio"
                    } else {
                        "http"
                    };
                    let state = if server.config.disabled {
                        State::Disabled
                    } else if connect || self.asked(root, &server) {
                        match self.connected(root, &server, false) {
                            Ok(connected) => {
                                let lists = connected.lists();
                                State::Connected {
                                    server: connected.client.server.clone(),
                                    tools: lists.tools.into_iter().map(|t| t.name).collect(),
                                    resources: lists.resources.len(),
                                    prompts: lists.prompts.len(),
                                }
                            }
                            Err(error) => State::Failed {
                                error: error_value(&error),
                            },
                        }
                    } else {
                        State::Idle
                    };
                    let filled = server.config.filled(root, &system_env);
                    let signed_in = !server.config.disabled
                        && filled
                            .signs_in()
                            .is_some_and(|url| self.signs.signed_in(url));
                    ServerInfo {
                        name: server.name,
                        origin: server.origin,
                        kind,
                        signed_in,
                        state,
                    }
                }
            })
            .collect()
    }

    /// Whether `server` of `root` was connected, or tried, with its current setup.
    fn asked(&self, root: &Path, server: &Server) -> bool {
        let config = server.config.filled(root, &system_env);
        lock(&self.kept)
            .get(&(root.to_path_buf(), server.name.clone()))
            .is_some_and(|kept| kept.config == config)
    }

    /// Stops `name` of `root` (every server when `None`) and connects it again.
    pub fn restart(&self, root: &Path, name: Option<&str>) {
        lock(&self.kept).retain(|(kept_root, kept_name), _| {
            kept_root != root || name.is_some_and(|name| name != kept_name)
        });
        for server in self.servers(root).into_iter().flatten() {
            if !server.config.disabled && name.is_none_or(|name| name == server.name) {
                let _ = self.connected(root, &server, true);
            }
        }
    }
}

fn error_value(error: &Error) -> Value {
    serde_json::to_value(error).unwrap_or(Value::Null)
}

/// Which of `tools`, those of servers, the model is told only the names of, by the setting `how`.
pub fn on_demand(how: Option<&str>, tools: &[&ToolSpec]) -> HashSet<String> {
    let all = match how {
        Some("always") => true,
        Some("never") => false,
        _ => devforge_ai::on_demand::size(tools) > ROOM,
    };
    let names = tools.iter().filter(|_| all);
    names.map(|tool| tool.def.name.clone()).collect()
}

/// A tool of a server.
struct ServerTool {
    server: String,
    tool: McpTool,
    connected: Arc<Connected>,
}

impl AgentTool for ServerTool {
    fn spec(&self) -> ToolSpec {
        let about = self.tool.description.as_deref().unwrap_or("").trim();
        let description = if about.is_empty() {
            format!("A tool of the MCP server \"{}\".", self.server)
        } else {
            format!("{about}\n\n(A tool of the MCP server \"{}\".)", self.server)
        };
        let mut schema = self.tool.input_schema.clone();
        if schema.get("type").is_none() {
            schema["type"] = json!("object");
        }
        ToolSpec {
            def: ToolDef {
                name: tool_name(&self.server, &self.tool.name),
                description,
                input_schema: schema,
            },
            risk: Risk::Execute,
        }
    }

    fn run(&self, cx: &ToolCx<'_>, input: &Value) -> Result<ToolAnswer> {
        let answer =
            self.connected
                .client
                .call_tool(&self.tool.name, input, CALL_TIMEOUT, cx.token)?;
        if answer.is_error {
            return Err(Error::new("mcp.tool-error")
                .with("server", self.server.clone())
                .with("reason", answer.text));
        }
        Ok(ToolAnswer {
            text: answer.text,
            ..ToolAnswer::default()
        })
    }
}

/// Sends `post` with `downloads`, as the user set the network up.
/// Sends `post` with the user's token for `url`, renewed once when the server refuses it.
fn signed(signs: &SignIns, url: &str, send: &HttpSend, post: &Post) -> Result<Answered> {
    let with = |token: &str| {
        let mut post = post.clone();
        let value = format!("Bearer {token}");
        post.headers.push(("Authorization".into(), value));
        send(&post)
    };
    let Some(token) = signs.token(url, None)? else {
        return send(post);
    };
    let answered = with(&token)?;
    if answered.status == 401
        && let Some(renewed) = signs.token(url, Some(&token))?
    {
        return with(&renewed);
    }
    Ok(answered)
}

pub fn http_sender(
    downloads: Arc<crate::downloads::Downloads>,
) -> impl Fn(&Post) -> Result<Answered> + Send + Sync + 'static {
    move |post| {
        let request = devforge_download::HttpRequest {
            method: if post.body.is_some() { "POST" } else { "GET" }.into(),
            url: post.url.clone(),
            headers: post.headers.clone(),
            body: post.body.clone().map(String::into_bytes),
            ..Default::default()
        };
        let answer = downloads.downloader()?.send(&request, HTTP_LIMIT)?;
        Ok(Answered {
            status: answer.status,
            headers: answer.headers,
            body: String::from_utf8_lossy(&answer.body).into_owned(),
        })
    }
}

#[derive(Debug, Deserialize)]
struct ListParams {
    workspace: PathBuf,
    #[serde(default)]
    connect: bool,
}

#[derive(Debug, Deserialize)]
struct SignInParams {
    workspace: PathBuf,
    name: String,
    #[serde(flatten, default)]
    told: Told,
}

#[derive(Debug, Deserialize)]
struct RestartParams {
    workspace: PathBuf,
    #[serde(default)]
    name: Option<String>,
}

/// The `aiMcp/*` routes: `aiMcp/servers {workspace, connect?}` lists the servers and what
/// became of them; `aiMcp/restart {workspace, name?}` connects them again;
/// `aiMcp/signIn {workspace, name, done, failed}` has the user sign in (the two texts are what
/// their browser shows in the end), `aiMcp/stopSignIn` stops that, `aiMcp/signOut {workspace,
/// name}` signs out;
/// `aiMcp/resources {workspace}` and `aiMcp/prompts {workspace}` list what they offer.
pub fn serve(
    servers: &Arc<McpServers>,
    projects: &Arc<crate::projects::Projects>,
    router: &mut Router,
) -> Result<()> {
    let (this, browser) = (Arc::clone(servers), Arc::clone(projects));
    router.request("aiMcp/signIn", move |params, _context| {
        let params: SignInParams = crate::sessions::from_value(params)?;
        let root = &params.workspace;
        this.sign_in(root, &params.name, &params.told, |url, port| {
            browser.open_sign_in(url, port)
        })?;
        crate::sessions::to_value(&this.list(root, false))
    })?;
    let this = Arc::clone(servers);
    router.request("aiMcp/stopSignIn", move |_params, _context| {
        this.stop_sign_in();
        Ok(Value::Null)
    })?;
    let this = Arc::clone(servers);
    router.request("aiMcp/signOut", move |params, _context| {
        let params: SignInParams = crate::sessions::from_value(params)?;
        this.sign_out(&params.workspace, &params.name)?;
        this.restart(&params.workspace, Some(&params.name));
        crate::sessions::to_value(&this.list(&params.workspace, false))
    })?;
    let this = Arc::clone(servers);
    router.request("aiMcp/servers", move |params, _context| {
        let params: ListParams = crate::sessions::from_value(params)?;
        serde_json::to_value(this.list(&params.workspace, params.connect))
            .map_err(|e| Error::new("protocol.encode").with("reason", e.to_string()))
    })?;
    let this = Arc::clone(servers);
    router.request("aiMcp/restart", move |params, _context| {
        let params: RestartParams = crate::sessions::from_value(params)?;
        this.restart(&params.workspace, params.name.as_deref());
        serde_json::to_value(this.list(&params.workspace, false))
            .map_err(|e| Error::new("protocol.encode").with("reason", e.to_string()))
    })?;
    let this = Arc::clone(servers);
    router.request("aiMcp/resources", move |params, _context| {
        let params: ListParams = crate::sessions::from_value(params)?;
        crate::sessions::to_value(&this.resources(&params.workspace))
    })?;
    let this = Arc::clone(servers);
    router.request("aiMcp/prompts", move |params, _context| {
        let params: ListParams = crate::sessions::from_value(params)?;
        crate::sessions::to_value(&this.prompts(&params.workspace))
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "ai_mcp_test.rs"]
mod tests;
