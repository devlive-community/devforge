//! Tasks the agent works on in the background, in the same window as its other sessions. A
//! plugin contributes how they are carried out (`org.devlive.devforge.platform.aiBackground`);
//! the page asks `aiAgent/background*`, and shows a task's agent session as any other.
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.aiBackground"]]
//! id = "worktrees"
//! impl = "background"
//! ```
//!
//! The code's methods, each with the `workspace` asked from: `tasks` answers `{available,
//! tasks: [{id, text, state, session?, finish?, error?, branch?}]}`, newest first, with a state
//! of `preparing`, `running`, `finished`, `applied` or `committed`; `start {text, options}` answers
//! `{task}`, with `options` handed on to `ai/agentStart` as they are; `changes {id}` answers `{changes: [{path, status}]}` and `file {id, path}`
//! `{left, right}`; `stop`, `apply`, `commit` and `discard` (`{id}`) answer nothing. The plugin
//! tells the pages that tasks changed by emitting `changed` (`ui/emit`).

use std::path::PathBuf;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};
use std::time::Duration;

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::Manifest;
use devforge_protocol::Router;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::sessions::from_value;

pub const AI_BACKGROUND_POINT: &str = "org.devlive.devforge.platform.aiBackground";
/// Making a worktree of a large repository takes a while.
const TIMEOUT: Duration = Duration::from_secs(120);

/// What a plugin contributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundDef {
    pub plugin: PluginId,
    pub implementation: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    #[allow(dead_code)]
    id: String,
    #[serde(rename = "impl")]
    implementation: String,
}

/// An `aiBackground` extension of `manifest`.
pub fn background_def(manifest: &Manifest, payload: &Value) -> Result<BackgroundDef> {
    let payload: Payload = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.extension.invalid")
            .with("plugin", manifest.id().as_str())
            .with("point", AI_BACKGROUND_POINT)
            .with("reason", e.to_string())
    })?;
    Ok(BackgroundDef {
        plugin: manifest.id().clone(),
        implementation: payload.implementation,
    })
}

type Caller = dyn Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value> + Send + Sync;

/// Who carries out background tasks: the first plugin that offers to.
#[derive(Default)]
pub struct Background {
    defs: RwLock<Vec<BackgroundDef>>,
    caller: OnceLock<Box<Caller>>,
}

impl std::fmt::Debug for Background {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Background").finish_non_exhaustive()
    }
}

impl Background {
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value>
        + Send
        + Sync
        + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn add(&self, def: BackgroundDef) {
        let mut defs = self.defs.write().unwrap_or_else(PoisonError::into_inner);
        defs.push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        let mut defs = self.defs.write().unwrap_or_else(PoisonError::into_inner);
        defs.retain(|def| def.plugin != *plugin);
    }

    fn def(&self) -> Option<BackgroundDef> {
        let defs = self.defs.read().unwrap_or_else(PoisonError::into_inner);
        defs.first().cloned()
    }

    /// Errors: `ai.background-unavailable`, and the plugin's own, with the `plugin` whose words
    /// tell them.
    fn call(&self, method: &str, args: &Value) -> Result<Value> {
        let unavailable = || Error::new("ai.background-unavailable");
        let def = self.def().ok_or_else(unavailable)?;
        let caller = self.caller.get().ok_or_else(unavailable)?;
        caller(&def.plugin, &def.implementation, method, args, TIMEOUT).map_err(|error| {
            if error.param("plugin").is_some() {
                error
            } else {
                error.with("plugin", def.plugin.as_str())
            }
        })
    }

    /// The tasks of `workspace` with the plugin carrying them out; null when none does.
    fn tasks(&self, workspace: &PathBuf) -> Result<Value> {
        let Some(def) = self.def() else {
            return Ok(Value::Null);
        };
        let mut answer = self.call("tasks", &json!({ "workspace": workspace }))?;
        if !answer["tasks"].is_array() {
            return Err(Error::new("ai.tool-answer-invalid")
                .with("plugin", def.plugin.as_str())
                .with("reason", "no list of tasks"));
        }
        answer["plugin"] = json!(def.plugin);
        Ok(answer)
    }
}

#[derive(Debug, Deserialize)]
struct TasksParams {
    workspace: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
struct StartParams {
    workspace: PathBuf,
    text: String,
    /// The mode, model, mentions and pictures that go along.
    #[serde(default)]
    options: Value,
}

/// What is done with a task.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Act {
    Stop,
    Changes,
    File,
    Apply,
    Commit,
    Discard,
}

impl Act {
    fn method(self) -> &'static str {
        match self {
            Act::Stop => "stop",
            Act::Changes => "changes",
            Act::File => "file",
            Act::Apply => "apply",
            Act::Commit => "commit",
            Act::Discard => "discard",
        }
    }
}

#[derive(Debug, Deserialize)]
struct ActParams {
    workspace: PathBuf,
    id: i64,
    act: Act,
    path: Option<String>,
}

/// The `aiAgent/background*` routes.
pub fn serve(background: &Arc<Background>, router: &mut Router) -> Result<()> {
    let this = Arc::clone(background);
    router.request("aiAgent/background", move |params, _context| {
        let params: TasksParams = from_value(params)?;
        params
            .workspace
            .map_or(Ok(Value::Null), |workspace| this.tasks(&workspace))
    })?;
    let this = Arc::clone(background);
    router.request("aiAgent/backgroundStart", move |params, _context| {
        let params: StartParams = from_value(params)?;
        this.call(
            "start",
            &json!({ "workspace": params.workspace, "text": params.text, "options": params.options }),
        )
    })?;
    let this = Arc::clone(background);
    router.request("aiAgent/backgroundAct", move |params, _context| {
        let params: ActParams = from_value(params)?;
        this.call(
            params.act.method(),
            &json!({ "workspace": params.workspace, "id": params.id, "path": params.path }),
        )
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "ai_background_test.rs"]
mod tests;
