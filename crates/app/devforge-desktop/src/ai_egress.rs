//! What leaves the machine for a model, and the record of it.
//!
//! Every request to a provider goes through [`Egress::send`] (answers) or [`Egress::fim`]
//! (completions at the cursor), which:
//!
//! 1. resolves the policy of the workspace (see [`devforge_ai::Policy`]): the defaults, the
//!    user's `ai.*` settings, the project's `.devforge/ai.toml`, and the organization's layer
//!    (set by whoever enforces one, locked);
//! 2. refuses a provider the policy leaves out, and any file of the request that the workspace's
//!    ignore rules keep home (`ai.policy-blocked`): the defaults, the root `.gitignore` and
//!    `.devforge/aiignore`;
//! 3. takes secrets out of what the user's side sends ([`devforge_ai::redact_request`]);
//! 4. records the request in the audit log (time, role, provider and model, files and ranges,
//!    what was redacted, token use, outcome), without its text unless `ai.saveBodies` is
//!    on, to debug.
//!
//! The project's terminal commands count only once the user trusted the workspace's policy
//! (`ai/trust`), since a cloned repository writes `.devforge/ai.toml`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use devforge_ai::{
    Ai, Delta, FimRequest, Ignore, Layer, Policy, Redactions, Request, Response, Route, Source,
    redact_fim, redact_request, redact_texts,
};
use devforge_base::{CancellationToken, Error, Result};
use devforge_protocol::Router;
use devforge_store::rusqlite::{OptionalExtension, params};
use devforge_store::{Migration, Store, sql_error};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::ai_paths::kept_home;
use crate::sessions::{from_value, to_value};
use crate::settings::SettingsService;

/// `{"<provider> <model>": tokens}`: how much each model takes in, when the user knows better.
const CONTEXT_SIZES: &str = "ai.contextSizes";
/// The smallest context the agent's own instructions and tools fit in.
const LEAST_CONTEXT: u64 = 16_000;
const NAMESPACE: &str = "ai-egress";
const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: "CREATE TABLE ai_audit (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              at INTEGER NOT NULL,
              workspace TEXT,
              role TEXT NOT NULL,
              provider TEXT NOT NULL,
              model TEXT NOT NULL,
              files TEXT NOT NULL,
              redactions TEXT NOT NULL,
              input INTEGER NOT NULL DEFAULT 0,
              output INTEGER NOT NULL DEFAULT 0,
              outcome TEXT NOT NULL,
              body TEXT
          );
          CREATE TABLE ai_trust (root TEXT PRIMARY KEY);",
    },
    // The parameters of a failure's error, so the log can tell it in the user's words.
    Migration {
        version: 2,
        sql: "ALTER TABLE ai_audit ADD COLUMN params TEXT;",
    },
];

/// The records kept; older ones are dropped.
const AUDIT_LIMIT: i64 = 10_000;
/// The texts of one request for vectors (some services take no more), and the requests under
/// way at a time.
const EMBED_LOT: usize = 10;
const EMBED_WORKERS: usize = 4;

/// The user's settings that make their layer.
pub const ENABLED: &str = "ai.enabled";
/// The role the agent asks in.
pub const AGENT_ROLE: &str = "agent";
pub const WEB: &str = "ai.web";
pub const AGENT_MODE: &str = "ai.agentMode";
pub const SANDBOX: &str = "ai.sandbox";
pub const SANDBOX_HOSTS: &str = "ai.sandboxHosts";
pub const TERMINAL: &str = "ai.terminal";
pub const SAVE_BODIES: &str = "ai.saveBodies";
/// The model of each role: `{chat: {provider, model, effort?}, …}`.
pub const ROLES: &str = "ai.roles";

/// The project's policy and ignore rules, relative to the workspace root.
pub const PROJECT_POLICY: &str = ".devforge/ai.toml";

/// The event each finished audit record is handed to plugins with `ai = ["audit"]` as.
pub const AUDITED: &str = "ai.audited";
pub const PROJECT_IGNORE: &str = ".devforge/aiignore";

/// What a request is for, as the audit log keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Exchange {
    /// The workspace the request is about, if any.
    #[serde(default)]
    pub workspace: Option<PathBuf>,
    /// The role asking (`chat`, `agent`, `completion`…).
    pub role: String,
    /// The files whose text it carries, relative to the workspace (`src/a.rs` or `src/a.rs:3-9`).
    #[serde(default)]
    pub files: Vec<String>,
}

impl Exchange {
    /// Whether the agent asks, whose own folders' Markdown may go out.
    fn agent(&self) -> bool {
        self.role == AGENT_ROLE
    }
}

/// One request in the audit log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: i64,
    /// Milliseconds since the epoch.
    pub at: i64,
    pub workspace: Option<String>,
    pub role: String,
    pub provider: String,
    pub model: String,
    pub files: Vec<String>,
    pub redactions: BTreeMap<String, usize>,
    pub input: u64,
    pub output: u64,
    /// `pending`, `ok`, `cancelled` or the error's code.
    pub outcome: String,
    /// The parameters of the error, when it failed.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub params: Map<String, Value>,
    /// What was sent and answered, when bodies are saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
}

/// An answer, and what was taken out of the request first.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub response: Response,
    pub redactions: Redactions,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn root_key(root: &Path) -> String {
    root.to_string_lossy().into_owned()
}

/// The policy gate and audit log of AI requests.
pub struct Egress {
    settings: Arc<SettingsService>,
    store: Arc<Store>,
    organization: RwLock<Option<Layer>>,
    /// Told each record once its request ended (central audit, see [`Egress::set_audited`]).
    audited: RwLock<Option<AuditListener>>,
    personal: RwLock<crate::ai_personal::Defaults>,
}

/// What is told of each finished audit record.
pub type AuditListener = Arc<dyn Fn(&AuditEntry) + Send + Sync>;

impl std::fmt::Debug for Egress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Egress").finish_non_exhaustive()
    }
}

impl Egress {
    pub fn new(settings: Arc<SettingsService>, store: Arc<Store>) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self {
            settings,
            store,
            organization: RwLock::new(None),
            audited: RwLock::new(None),
            personal: RwLock::default(),
        })
    }

    /// The organization's layer, which nothing below can widen; `None` removes it.
    pub fn set_organization(&self, layer: Option<Layer>) {
        *self
            .organization
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = layer;
    }

    /// The organization's layer, if one is set.
    pub fn organization(&self) -> Option<Layer> {
        self.organization
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Tells `listener` each record once its request ended, without the bodies kept for
    /// debugging.
    pub fn set_audited(&self, listener: AuditListener) {
        *self
            .audited
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(listener);
    }

    pub(crate) fn setting(&self, key: &str) -> Option<Value> {
        self.settings.values(&[key.to_string()]).remove(key)
    }

    /// The user's layer, from the `ai.*` settings.
    pub fn user_layer(&self) -> Layer {
        let sandbox: Option<devforge_ai::Sandbox> = self
            .setting(SANDBOX)
            .and_then(|v| serde_json::from_value(v).ok());
        Layer {
            enabled: self.setting(ENABLED).and_then(|v| v.as_bool()),
            web: self.setting(WEB).and_then(|v| v.as_bool()),
            agent_mode: self
                .setting(AGENT_MODE)
                .and_then(|v| serde_json::from_value(v).ok()),
            sandbox,
            // Only where it applies: it would otherwise shorten a project's list.
            sandbox_hosts: (sandbox == Some(devforge_ai::Sandbox::Hosts))
                .then(|| self.setting(SANDBOX_HOSTS))
                .flatten()
                .and_then(|v| serde_json::from_value(v).ok()),
            terminal: self
                .setting(TERMINAL)
                .and_then(|v| serde_json::from_value(v).ok()),
            roles: self
                .setting(ROLES)
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default(),
            ..Layer::default()
        }
    }

    /// The layer the project's `.devforge/ai.toml` writes, if it has one. Errors:
    /// `ai.policy-invalid` (`path`, `reason`).
    pub fn project_layer(root: &Path) -> Result<Option<Layer>> {
        let path = root.join(PROJECT_POLICY);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(Error::new("ai.policy-invalid")
                    .with("path", PROJECT_POLICY)
                    .with("reason", e.to_string()));
            }
        };
        toml::from_str(&text).map(Some).map_err(|e| {
            Error::new("ai.policy-invalid")
                .with("path", PROJECT_POLICY)
                .with("reason", e.message().to_string())
        })
    }

    /// Whether the user trusted the policy of the workspace at `root`.
    pub fn trusted(&self, root: &Path) -> Result<bool> {
        self.store.with(|db| {
            db.query_row(
                "SELECT 1 FROM ai_trust WHERE root = ?1",
                params![root_key(root)],
                |_| Ok(()),
            )
            .optional()
            .map(|found| found.is_some())
            .map_err(|e| sql_error(&e))
        })
    }

    pub fn set_trusted(&self, root: &Path, trusted: bool) -> Result<()> {
        self.store.with(|db| {
            let sql = if trusted {
                "INSERT OR IGNORE INTO ai_trust (root) VALUES (?1)"
            } else {
                "DELETE FROM ai_trust WHERE root = ?1"
            };
            db.execute(sql, params![root_key(root)])
                .map(|_| ())
                .map_err(|e| sql_error(&e))
        })
    }

    /// The policy in force for `workspace` (or outside any).
    pub fn policy(&self, workspace: Option<&Path>) -> Result<Policy> {
        let mut layers = vec![(Source::User, self.user_layer())];
        let mut trusted = false;
        if let Some(root) = workspace {
            if let Some(layer) = Self::project_layer(root)? {
                layers.push((Source::Project, layer));
            }
            trusted = self.trusted(root)?;
        }
        if let Some(layer) = self
            .organization
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        {
            layers.push((Source::Organization, layer));
        }
        Ok(Policy::resolve(&layers, trusted))
    }

    /// The ignore rules of the workspace at `root`.
    pub fn ignore(root: &Path) -> Ignore {
        let mut ignore = Ignore::default();
        for file in [".gitignore", PROJECT_IGNORE] {
            if let Ok(text) = std::fs::read_to_string(root.join(file)) {
                ignore.add(&text);
            }
        }
        ignore
    }

    /// The folders of a project that are the agent's, the one the user named first.
    pub fn agent_folders(&self) -> Vec<String> {
        let setting = self.setting(crate::ai_folder::SETTING);
        crate::ai_folder::folders(setting.as_ref().and_then(Value::as_str))
    }

    /// Where the user's folder for the agent is unless they name one; without this there is none.
    pub fn set_personal(&self, defaults: crate::ai_personal::Defaults) {
        *self.personal.write().unwrap_or_else(|p| p.into_inner()) = defaults;
    }

    pub fn personal_defaults(&self) -> crate::ai_personal::Defaults {
        let defaults = self.personal.read().unwrap_or_else(|p| p.into_inner());
        defaults.clone()
    }

    pub fn personal_setting(&self) -> String {
        let setting = self.setting(crate::ai_personal::SETTING);
        setting
            .as_ref()
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    }

    /// The tokens of context the user gives the model of `route` in the agent, if they chose.
    pub fn context_size(&self, route: &Route) -> Option<u64> {
        let sizes = self.setting(CONTEXT_SIZES)?;
        let size = sizes.get(format!("{} {}", route.provider, route.model))?;
        size.as_u64().filter(|size| *size >= LEAST_CONTEXT)
    }

    /// The user's commands that run while the agent works.
    pub fn hooks(&self) -> Vec<crate::ai_hooks::Hook> {
        crate::ai_hooks::hooks(self.setting(crate::ai_hooks::SETTING).as_ref())
    }

    /// The files of the agents the user lets change files.
    pub fn changing_agents(&self) -> Vec<PathBuf> {
        self.files_of(crate::ai_subagents::CHANGING)
    }

    /// The files of the skills, commands and agents the user turned off.
    pub fn extras_off(&self) -> Vec<PathBuf> {
        self.files_of(crate::ai_skills::OFF)
    }

    fn files_of(&self, setting: &str) -> Vec<PathBuf> {
        let setting = self.setting(setting);
        let files = setting.as_ref().and_then(Value::as_array);
        let paths = files.into_iter().flatten().filter_map(Value::as_str);
        paths.map(PathBuf::from).collect()
    }

    /// The user's folder for the agent in every project.
    pub fn personal(&self) -> Option<crate::ai_personal::Personal> {
        self.personal_defaults().personal(&self.personal_setting())
    }

    /// As [`Egress::ignore`], for the agent: the Markdown of its folders may go out although
    /// Git ignores them.
    pub fn agent_ignore(&self, root: &Path) -> Ignore {
        let mut ignore = Ignore::default();
        let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap_or_default();
        ignore.add(&read(".gitignore"));
        ignore.add(&crate::ai_folder::taken_back(&self.agent_folders()));
        ignore.add(&read(PROJECT_IGNORE));
        ignore
    }

    /// Refuses `exchange` when one of its files is kept home. Errors: `ai.policy-blocked`
    /// (`path`).
    pub fn check_files(exchange: &Exchange) -> Result<()> {
        let Some(root) = &exchange.workspace else {
            return Ok(());
        };
        Self::check(exchange, root, &Self::ignore(root))
    }

    fn check(exchange: &Exchange, root: &Path, ignore: &Ignore) -> Result<()> {
        for file in &exchange.files {
            // Not of the project; looked at when it was read.
            if exchange.agent() && file.starts_with(crate::ai_personal::PREFIX) {
                continue;
            }
            let path = file
                .rsplit_once(':')
                .map_or(file.as_str(), |(path, range)| {
                    if range.chars().all(|c| c.is_ascii_digit() || c == '-') {
                        path
                    } else {
                        file.as_str()
                    }
                });
            if kept_home(ignore, root, path) {
                return Err(Error::new("ai.policy-blocked").with("path", path));
            }
        }
        Ok(())
    }

    fn gate(&self, exchange: &Exchange, route: &Route) -> Result<()> {
        self.policy(exchange.workspace.as_deref())?
            .allows(&route.provider)?;
        match &exchange.workspace {
            Some(root) if exchange.agent() => Self::check(exchange, root, &self.agent_ignore(root)),
            _ => Self::check_files(exchange),
        }
    }

    fn begin(
        &self,
        exchange: &Exchange,
        route: &Route,
        redactions: &Redactions,
        body: Option<Value>,
    ) -> Result<i64> {
        let files = serde_json::to_string(&exchange.files).unwrap_or_default();
        let redactions = serde_json::to_string(redactions).unwrap_or_default();
        let body = body
            .filter(|_| self.setting(SAVE_BODIES).and_then(|v| v.as_bool()) == Some(true))
            .map(|b| b.to_string());
        self.store.with(|db| {
            db.execute(
                "INSERT INTO ai_audit
                     (at, workspace, role, provider, model, files, redactions, outcome, body)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', ?8)",
                params![
                    now_ms(),
                    exchange.workspace.as_deref().map(root_key),
                    exchange.role,
                    route.provider,
                    route.model,
                    files,
                    redactions,
                    body,
                ],
            )
            .map_err(|e| sql_error(&e))?;
            let id = db.last_insert_rowid();
            db.execute(
                "DELETE FROM ai_audit WHERE id <= ?1",
                params![id - AUDIT_LIMIT],
            )
            .map_err(|e| sql_error(&e))?;
            Ok(id)
        })
    }

    fn failed(&self, id: i64, error: &Error) {
        if error.is_cancelled() {
            self.end(id, "cancelled", (0, 0), None, None);
        } else {
            let params = serde_json::to_string(error.params()).ok();
            self.end(id, error.code(), (0, 0), None, params.as_deref());
        }
    }

    fn end(
        &self,
        id: i64,
        outcome: &str,
        usage: (u64, u64),
        answer: Option<&str>,
        params: Option<&str>,
    ) {
        let done = self.store.with(|db| {
            db.execute(
                "UPDATE ai_audit SET outcome = ?2, input = ?3, output = ?4, params = ?6,
                     body = CASE WHEN body IS NULL OR ?5 IS NULL THEN body
                                 ELSE json_set(body, '$.answer', ?5) END
                 WHERE id = ?1",
                params![
                    id,
                    outcome,
                    i64::try_from(usage.0).unwrap_or(i64::MAX),
                    i64::try_from(usage.1).unwrap_or(i64::MAX),
                    answer,
                    params,
                ],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        });
        if let Err(error) = done {
            tracing::warn!(code = error.code(), %error, "the AI audit record was not finished");
            return;
        }
        let listener = self
            .audited
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(listener) = listener {
            match self.records("WHERE id = ?1", id) {
                Ok(records) => {
                    for mut record in records {
                        record.body = None;
                        listener(&record);
                    }
                }
                Err(error) => tracing::warn!(%error, "an AI audit record was not told"),
            }
        }
    }

    /// Streams the answer to `request` at `route`, as the policy allows.
    pub fn send(
        &self,
        ai: &Ai,
        exchange: &Exchange,
        route: &Route,
        request: &Request,
        token: &CancellationToken,
        sink: &mut dyn FnMut(&Delta),
    ) -> Result<Sent> {
        self.gate(exchange, route)?;
        let mut request = request.clone();
        let redactions = redact_request(&mut request);
        let id = self.begin(
            exchange,
            route,
            &redactions,
            Some(json!({ "request": request })),
        )?;
        let outcome = ai.run(route, &request, token, sink);
        match &outcome {
            Ok(response) => self.end(
                id,
                "ok",
                (response.usage.input, response.usage.output),
                Some(&response.message.text()),
                None,
            ),
            Err(error) => self.failed(id, error),
        }
        Ok(Sent {
            response: outcome?,
            redactions,
        })
    }

    /// Fills in the code at the cursor, as the policy allows.
    pub fn fim(
        &self,
        ai: &Ai,
        exchange: &Exchange,
        route: &Route,
        request: &FimRequest,
        token: &CancellationToken,
    ) -> Result<String> {
        self.gate(exchange, route)?;
        let mut request = request.clone();
        let redactions = redact_fim(&mut request);
        let id = self.begin(
            exchange,
            route,
            &redactions,
            Some(json!({ "request": request })),
        )?;
        let outcome = ai.fim(route, &request, token);
        match &outcome {
            Ok(text) => self.end(id, "ok", (0, 0), Some(text), None),
            Err(error) => self.failed(id, error),
        }
        outcome
    }

    /// The vectors `route`'s model makes of `texts`, as the policy allows and in lots a service
    /// takes, several at a time. Kept as one record.
    pub fn embed(
        &self,
        ai: &Ai,
        exchange: &Exchange,
        route: &Route,
        texts: &[String],
        token: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>> {
        self.gate(exchange, route)?;
        let mut texts = texts.to_vec();
        let redactions = redact_texts(&mut texts);
        let id = self.begin(
            exchange,
            route,
            &redactions,
            Some(json!({ "request": { "texts": texts } })),
        )?;
        let lots: Vec<&[String]> = texts.chunks(EMBED_LOT).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        // The first failure stops the others: they would mostly fail alike.
        let stop = token.child();
        let work = || {
            let mut made = Vec::new();
            loop {
                let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(lot) = lots.get(at) else {
                    return Ok(made);
                };
                match ai.embed(route, lot, &stop) {
                    Ok(answer) => made.push((at, answer)),
                    Err(error) => {
                        stop.cancel();
                        return Err(error);
                    }
                }
            }
        };
        let outcomes: Vec<Result<Vec<_>>> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..lots.len().min(EMBED_WORKERS))
                .map(|_| scope.spawn(work))
                .collect();
            workers
                .into_iter()
                .map(|worker| {
                    worker
                        .join()
                        .unwrap_or_else(|_| Err(Error::new("ai.provider-unavailable")))
                })
                .collect()
        });
        let mut made = Vec::new();
        let mut failed: Option<Error> = None;
        for outcome in outcomes {
            match outcome {
                Ok(lots) => made.extend(lots),
                // The one that stopped the others tells why.
                Err(error) if failed.as_ref().is_none_or(Error::is_cancelled) => {
                    failed = Some(error);
                }
                Err(_) => {}
            }
        }
        if let Some(error) = failed {
            self.failed(id, &error);
            return Err(error);
        }
        made.sort_by_key(|(at, _)| *at);
        let tokens = made.iter().map(|(_, answer)| answer.tokens).sum();
        self.end(id, "ok", (tokens, 0), None, None);
        Ok(made
            .into_iter()
            .flat_map(|(_, answer)| answer.vectors)
            .collect())
    }

    /// The latest `limit` records, newest first.
    pub fn audit(&self, limit: u32) -> Result<Vec<AuditEntry>> {
        self.records("ORDER BY id DESC LIMIT ?1", i64::from(limit))
    }

    /// The records `filter` (an SQL tail with one parameter, `value`) picks.
    fn records(&self, filter: &str, value: i64) -> Result<Vec<AuditEntry>> {
        self.store.with(|db| {
            let mut query = db
                .prepare(&format!(
                    "SELECT id, at, workspace, role, provider, model, files, redactions, input,
                            output, outcome, body, params
                     FROM ai_audit {filter}"
                ))
                .map_err(|e| sql_error(&e))?;
            let rows = query
                .query_map(params![value], |row| {
                    let files: String = row.get(6)?;
                    let redactions: String = row.get(7)?;
                    let body: Option<String> = row.get(11)?;
                    let failure: Option<String> = row.get(12)?;
                    Ok(AuditEntry {
                        id: row.get(0)?,
                        at: row.get(1)?,
                        workspace: row.get(2)?,
                        role: row.get(3)?,
                        provider: row.get(4)?,
                        model: row.get(5)?,
                        files: serde_json::from_str(&files).unwrap_or_default(),
                        redactions: serde_json::from_str(&redactions).unwrap_or_default(),
                        input: row.get::<_, i64>(8)?.try_into().unwrap_or_default(),
                        output: row.get::<_, i64>(9)?.try_into().unwrap_or_default(),
                        outcome: row.get(10)?,
                        params: failure
                            .and_then(|p| serde_json::from_str(&p).ok())
                            .unwrap_or_default(),
                        body: body.and_then(|b| serde_json::from_str(&b).ok()),
                    })
                })
                .map_err(|e| sql_error(&e))?;
            rows.collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|e| sql_error(&e))
        })
    }

    /// Forgets every record.
    pub fn clear_audit(&self) -> Result<()> {
        self.store.with(|db| {
            db.execute("DELETE FROM ai_audit", [])
                .map(|_| ())
                .map_err(|e| sql_error(&e))
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceParams {
    #[serde(default)]
    workspace: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IgnoredParams {
    workspace: PathBuf,
    paths: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrustParams {
    workspace: PathBuf,
    trusted: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuditParams {
    #[serde(default)]
    limit: Option<u32>,
}

/// The routes of the policy and the audit log.
pub fn serve(egress: &Arc<Egress>, router: &mut Router) -> Result<()> {
    let gate = Arc::clone(egress);
    router.request("ai/policy", move |params, _context| {
        let params: WorkspaceParams = from_value(params)?;
        let policy = gate.policy(params.workspace.as_deref())?;
        let trusted = match &params.workspace {
            Some(root) => gate.trusted(root)?,
            None => false,
        };
        let mut answer = to_value(&policy)?;
        answer["trusted"] = json!(trusted);
        Ok(answer)
    })?;
    router.request("ai/ignored", move |params, _context| {
        let params: IgnoredParams = from_value(params)?;
        let ignore = Egress::ignore(&params.workspace);
        to_value(
            &params
                .paths
                .iter()
                .map(|p| kept_home(&ignore, &params.workspace, p))
                .collect::<Vec<_>>(),
        )
    })?;
    let trust = Arc::clone(egress);
    router.request("ai/trust", move |params, _context| {
        let params: TrustParams = from_value(params)?;
        trust.set_trusted(&params.workspace, params.trusted)?;
        Ok(Value::Null)
    })?;
    let log = Arc::clone(egress);
    router.request("ai/audit", move |params, _context| {
        let params: AuditParams = from_value(params)?;
        to_value(&log.audit(params.limit.unwrap_or(200).min(1000))?)
    })?;
    let clear = Arc::clone(egress);
    router.request("ai/clearAudit", move |_params, _context| {
        clear.clear_audit()?;
        Ok(Value::Null)
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "ai_egress_test.rs"]
mod tests;
