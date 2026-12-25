//! Tools plugins give the agent (`org.devlive.devforge.platform.aiTool`): the name the model calls
//! (`tool`), what it is for in the model's words (`instructions`, plain English, not a text key:
//! the user never reads it), the JSON Schema of its input, a risk, and the plugin code that runs
//! it.
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.aiTool"]]
//! id = "status"
//! tool = "git_status"
//! instructions = "The changed files of the project's repository."
//! risk = "read"
//! impl = "ai"
//! schema = { type = "object", properties = { path = { type = "string" } } }
//! ```
//!
//! The code's `run {tool, input, workspace}` answers `{text, files?}`: the text for the model
//! and the files (relative to the workspace) whose content it carries. One that takes long
//! answers `{pending, progress?: [{title, state, doing?}]}` at once and is asked again with
//! `poll {tool, pending, workspace}`, until it answers as above (with a last `progress`) or the user stops it
//! (`cancel {tool, pending}`). A tool that changes files (risk `edit` or `execute`) may give
//! them back as `changes: [{path, before, after}]`: the IDE writes them, all or none, so they
//! are marked and can be taken back, and tells `applied {tool, keep, refused}` with the answer's
//! own `keep` and the files that were in the way. An answer naming a file
//! the AI ignore rules keep home is refused (`ai.policy-blocked`), so a plugin cannot carry
//! one out. A tool of the platform's own name wins over a plugin's.

use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use devforge_ai::{Risk, ToolDef, ToolSpec};
use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::Manifest;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ai_ide_tools::{FileText, Ide, write_files};
use crate::ai_paths::kept_home;
use crate::ai_tools::{AgentTool, Progress, ToolAnswer, ToolCx};

pub const AI_TOOL_POINT: &str = "org.devlive.devforge.platform.aiTool";
/// The method a tool's code answers.
const RUN: &str = "run";
/// The method a pending call is asked with, and how often.
const POLL: &str = "poll";
const POLL_EVERY: Duration = Duration::from_millis(500);
const CANCEL: &str = "cancel";
const APPLIED: &str = "applied";
const RUN_TIMEOUT: Duration = Duration::from_secs(120);
/// The longest name and description a model is given.
const NAME_CHARS: usize = 64;
const DESCRIPTION_CHARS: usize = 2_000;

/// A tool a plugin contributes.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginToolDef {
    pub plugin: PluginId,
    pub spec: ToolSpec,
    pub implementation: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    #[allow(dead_code)]
    id: String,
    tool: String,
    instructions: String,
    risk: Risk,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    schema: Option<Value>,
}

fn tool_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && name.len() <= NAME_CHARS
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// An `aiTool` extension of `manifest`.
pub fn tool_def(manifest: &Manifest, payload: &Value) -> Result<PluginToolDef> {
    let plugin = manifest.id();
    let invalid = |reason: &str| {
        Error::new("plugin.extension.invalid")
            .with("plugin", plugin.as_str())
            .with("point", AI_TOOL_POINT)
            .with("reason", reason)
    };
    let payload: Payload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(&e.to_string()))?;
    if !tool_name(&payload.tool) {
        return Err(invalid(
            "a name of lowercase letters, digits and underscores, at most 64",
        ));
    }
    let description = payload.instructions.trim();
    if description.is_empty() || description.chars().count() > DESCRIPTION_CHARS {
        return Err(invalid("instructions of at most 2000 characters"));
    }
    let schema = payload
        .schema
        .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
    if schema.get("type").and_then(Value::as_str) != Some("object") {
        return Err(invalid("a schema of an object"));
    }
    Ok(PluginToolDef {
        plugin: plugin.clone(),
        spec: ToolSpec {
            def: ToolDef {
                name: payload.tool,
                description: description.to_string(),
                input_schema: schema,
            },
            risk: payload.risk,
        },
        implementation: payload.implementation,
    })
}

type Caller = dyn Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value> + Send + Sync;

/// The tools plugins contribute.
#[derive(Default)]
pub struct PluginTools {
    defs: RwLock<Vec<PluginToolDef>>,
    caller: Arc<OnceLock<Box<Caller>>>,
    ide: Arc<OnceLock<Arc<Ide>>>,
}

impl std::fmt::Debug for PluginTools {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginTools").finish_non_exhaustive()
    }
}

fn write<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl PluginTools {
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value>
        + Send
        + Sync
        + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    /// Lends what writes the files a tool changed.
    pub fn set_ide(&self, ide: &Arc<Ide>) {
        let _ = self.ide.set(Arc::clone(ide));
    }

    /// Adds `def`; a tool of the same name another plugin gave stays, and this one is left out.
    pub fn add(&self, def: PluginToolDef) {
        let mut defs = write(&self.defs);
        if defs.iter().any(|d| d.spec.def.name == def.spec.def.name) {
            tracing::warn!(
                tool = def.spec.def.name,
                plugin = def.plugin.as_str(),
                "an AI tool of a name already taken was left out"
            );
            return;
        }
        defs.push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        write(&self.defs).retain(|def| def.plugin != *plugin);
    }

    /// The tools, ready to run.
    pub fn tools(&self) -> Vec<Arc<dyn AgentTool>> {
        self.defs
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(|def| {
                Arc::new(PluginTool {
                    def: def.clone(),
                    caller: Arc::clone(&self.caller),
                    ide: Arc::clone(&self.ide),
                }) as Arc<dyn AgentTool>
            })
            .collect()
    }
}

struct PluginTool {
    def: PluginToolDef,
    caller: Arc<OnceLock<Box<Caller>>>,
    ide: Arc<OnceLock<Arc<Ide>>>,
}

#[derive(Deserialize)]
struct Answer {
    text: String,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    changes: Vec<FileText>,
    #[serde(default)]
    keep: Value,
}

#[derive(Deserialize)]
struct Pending {
    pending: Value,
    #[serde(default)]
    progress: Vec<Progress>,
}

impl PluginTool {
    fn call(&self, method: &str, mut args: Value) -> Result<Value> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("ai.tool-unavailable"))?;
        args["tool"] = json!(self.def.spec.def.name);
        let implementation = &self.def.implementation;
        caller(&self.def.plugin, implementation, method, &args, RUN_TIMEOUT)
    }

    fn invalid(&self, reason: impl std::fmt::Display) -> Error {
        Error::new("ai.tool-answer-invalid")
            .with("plugin", self.def.plugin.as_str())
            .with("reason", reason.to_string())
    }

    /// Asks a pending call until it answers. Errors: the call's, `cancelled`.
    fn wait(&self, cx: &ToolCx<'_>, mut answer: Value) -> Result<Value> {
        while answer.get("pending").is_some_and(|p| !p.is_null()) {
            let Pending { pending, progress } =
                serde_json::from_value(answer).map_err(|e| self.invalid(e))?;
            (cx.tell)(&progress);
            let asked = std::time::Instant::now();
            while asked.elapsed() < POLL_EVERY {
                if cx.token.is_cancelled() {
                    let _ = self.call(CANCEL, json!({ "pending": pending }));
                    return Err(Error::cancelled());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            answer = self.call(POLL, json!({ "pending": pending, "workspace": cx.root }))?;
        }
        if let Some(parts) = answer.get("progress") {
            let parts: Vec<Progress> =
                serde_json::from_value(parts.clone()).map_err(|e| self.invalid(e))?;
            (cx.tell)(&parts);
        }
        Ok(answer)
    }

    /// Brings `changes` into the project and tells the plugin; what to add to its answer.
    fn write(
        &self,
        cx: &ToolCx<'_>,
        changes: &[FileText],
        keep: &Value,
    ) -> Result<(String, Option<devforge_refactor::Undo>)> {
        if !matches!(self.def.spec.risk, Risk::Edit | Risk::Execute) {
            return Err(self.invalid("a tool of this risk changes no files"));
        }
        let ide = self
            .ide
            .get()
            .ok_or_else(|| Error::new("ai.tool-unavailable"))?;
        let written = write_files(ide, cx, changes);
        let refused = match &written {
            Ok(Ok(_)) => Vec::new(),
            Ok(Err(refused)) => refused.clone(),
            Err(_) => changes.iter().map(|file| file.path.clone()).collect(),
        };
        if let Err(error) = self.call(APPLIED, json!({ "keep": keep, "refused": refused })) {
            tracing::warn!(code = error.code(), %error, "a plugin did not take note of its changes");
        }
        Ok(match written? {
            Ok(undo) => (String::new(), Some(undo)),
            Err(refused) => (
                format!(
                    "\nNone of the changes was brought into the project: {} changed meanwhile or \
                     may not be changed.",
                    refused.join(", ")
                ),
                None,
            ),
        })
    }
}

impl AgentTool for PluginTool {
    fn spec(&self) -> ToolSpec {
        self.def.spec.clone()
    }

    fn run(&self, cx: &ToolCx<'_>, input: &Value) -> Result<ToolAnswer> {
        let answer = self.call(RUN, json!({ "input": input, "workspace": cx.root }))?;
        let Answer {
            mut text,
            files,
            changes,
            keep,
        } = serde_json::from_value(self.wait(cx, answer)?).map_err(|e| self.invalid(e))?;
        let files: Vec<String> = files
            .into_iter()
            .map(|file| {
                Path::new(&file)
                    .strip_prefix(cx.root)
                    .map_or(file.clone(), |p| p.to_string_lossy().replace('\\', "/"))
            })
            .collect();
        if let Some(blocked) = files
            .iter()
            .find(|file| kept_home(cx.ignore, cx.root, file))
        {
            return Err(Error::new("ai.policy-blocked").with("path", blocked.clone()));
        }
        let mut undo = None;
        if !changes.is_empty() {
            let (more, written) = self.write(cx, &changes, &keep)?;
            text.push_str(&more);
            undo = written;
        }
        Ok(ToolAnswer {
            text,
            files,
            undo,
            ..ToolAnswer::default()
        })
    }
}

#[cfg(test)]
#[path = "ai_plugin_tools_test.rs"]
mod tests;
