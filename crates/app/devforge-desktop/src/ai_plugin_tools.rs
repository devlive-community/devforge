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
//! and the files (relative to the workspace) whose content it carries. An answer naming a file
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

use crate::ai_paths::kept_home;
use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx};

pub const AI_TOOL_POINT: &str = "org.devlive.devforge.platform.aiTool";
/// The method a tool's code answers.
const RUN: &str = "run";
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
                }) as Arc<dyn AgentTool>
            })
            .collect()
    }
}

struct PluginTool {
    def: PluginToolDef,
    caller: Arc<OnceLock<Box<Caller>>>,
}

#[derive(Deserialize)]
struct Answer {
    text: String,
    #[serde(default)]
    files: Vec<String>,
}

impl AgentTool for PluginTool {
    fn spec(&self) -> ToolSpec {
        self.def.spec.clone()
    }

    fn run(&self, cx: &ToolCx<'_>, input: &Value) -> Result<ToolAnswer> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("ai.tool-unavailable"))?;
        let answer = caller(
            &self.def.plugin,
            &self.def.implementation,
            RUN,
            &json!({ "tool": self.def.spec.def.name, "input": input, "workspace": cx.root }),
            RUN_TIMEOUT,
        )?;
        let Answer { text, files } = serde_json::from_value(answer).map_err(|e| {
            Error::new("ai.tool-answer-invalid")
                .with("plugin", self.def.plugin.as_str())
                .with("reason", e.to_string())
        })?;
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
        Ok(ToolAnswer {
            text,
            files,
            undo: None,
        })
    }
}

#[cfg(test)]
#[path = "ai_plugin_tools_test.rs"]
mod tests;
