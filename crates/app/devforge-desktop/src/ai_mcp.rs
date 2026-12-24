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
//! same; one that failed is tried again after a while, or at once on `aiMcp/restart`.
//!
//! Errors: `mcp.config-invalid` (`server`, `reason`), `mcp.tool-error` (`server`, `reason`), and
//! those of [`crate::mcp`].

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_ai::{Risk, ToolDef, ToolSpec};
use devforge_base::{Error, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai_egress::Egress;
use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx};
use crate::mcp::{Answered, Client, Http, Launch, McpTool, Post, StdioServer};
use crate::settings::SettingsService;

pub const SERVERS: &str = "ai.mcpServers";
pub const PROJECT_FILE: &str = ".devforge/mcp.json";
/// How long a server that failed to connect is left before it is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(120);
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
            disabled: self.disabled,
        }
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
    #[serde(flatten)]
    pub state: State,
}

struct Connected {
    client: Client,
    tools: Vec<McpTool>,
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
    /// `send` sends an HTTP request through the user's network setup.
    pub fn new(
        settings: Arc<SettingsService>,
        egress: Arc<Egress>,
        send: impl Fn(&Post) -> Result<Answered> + Send + Sync + 'static,
    ) -> Self {
        Self {
            settings,
            egress,
            send: Arc::new(send),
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
                Box::new(Http::new(
                    url.clone(),
                    config
                        .headers
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                    move |post| send(post),
                ))
            }
            (None, None) => return Err(Error::new("mcp.config-invalid")),
        };
        let client = Client::connect(transport)?;
        let tools = client.tools()?;
        Ok(Connected { client, tools })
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
            Some(Slot::Connected(connected)) => return Ok(Arc::clone(connected)),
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

    /// The tools of `root`'s servers, connecting those not yet connected; a server that cannot
    /// be reached is left out.
    pub fn tools(&self, root: &Path) -> Vec<Arc<dyn AgentTool>> {
        let mut tools: Vec<Arc<dyn AgentTool>> = Vec::new();
        for server in self.servers(root).into_iter().flatten() {
            if server.config.disabled {
                continue;
            }
            let Ok(connected) = self.connected(root, &server, false) else {
                continue;
            };
            for tool in &connected.tools {
                tools.push(Arc::new(ServerTool {
                    server: server.name.clone(),
                    tool: tool.clone(),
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
                            Ok(connected) => State::Connected {
                                server: connected.client.server.clone(),
                                tools: connected.tools.iter().map(|t| t.name.clone()).collect(),
                            },
                            Err(error) => State::Failed {
                                error: error_value(&error),
                            },
                        }
                    } else {
                        State::Idle
                    };
                    ServerInfo {
                        name: server.name,
                        origin: server.origin,
                        kind,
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
pub fn http_sender(
    downloads: Arc<crate::downloads::Downloads>,
) -> impl Fn(&Post) -> Result<Answered> + Send + Sync + 'static {
    move |post| {
        let request = devforge_download::HttpRequest {
            method: "POST".into(),
            url: post.url.clone(),
            headers: post.headers.clone(),
            body: Some(post.body.clone().into_bytes()),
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
struct RestartParams {
    workspace: PathBuf,
    #[serde(default)]
    name: Option<String>,
}

/// The `aiMcp/*` routes: `aiMcp/servers {workspace, connect?}` lists the servers and what
/// became of them; `aiMcp/restart {workspace, name?}` connects them again.
pub fn serve(servers: &Arc<McpServers>, router: &mut Router) -> Result<()> {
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
    Ok(())
}

#[cfg(test)]
#[path = "ai_mcp_test.rs"]
mod tests;
