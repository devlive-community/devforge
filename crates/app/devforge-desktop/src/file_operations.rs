//! Plugins that want to know of files before they go, such as one keeping their history:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.fileOperation"]]
//! id = "history"
//! impl = "history"
//! ```
//!
//! Its code is called `deleting {paths}` with the files and folders about to be deleted, still
//! there, and they are deleted once it has answered, failed or taken [`TIMEOUT`]. Plugins that
//! run hear the event [`MOVED`] (`{from, to}`) after a file or folder was renamed or moved.

use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

use devforge_base::{Error, PluginId, Result};
use serde::Deserialize;
use serde_json::{Value, json};

/// The platform's extension point for what happens to files.
pub const FILE_OPERATION_POINT: &str = "org.devlive.devforge.platform.fileOperation";
/// The event of a file or folder renamed or moved.
pub const MOVED: &str = "platform.files.moved";
/// How long deleting waits for one plugin.
pub const TIMEOUT: Duration = Duration::from_secs(5);

/// A `fileOperation` extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationDef {
    pub plugin: PluginId,
    pub id: String,
    pub implementation: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    id: String,
    #[serde(rename = "impl")]
    implementation: String,
}

/// A `fileOperation` extension of `plugin`.
pub fn operation_def(plugin: &PluginId, payload: &Value) -> Result<OperationDef> {
    let Payload { id, implementation } = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", FILE_OPERATION_POINT)
            .with("reason", e.to_string())
    })?;
    Ok(OperationDef {
        plugin: plugin.clone(),
        id,
        implementation,
    })
}

type Caller = dyn Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync;

#[derive(Default)]
pub struct FileOperations {
    defs: RwLock<Vec<OperationDef>>,
    caller: OnceLock<Box<Caller>>,
}

impl std::fmt::Debug for FileOperations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileOperations")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

impl FileOperations {
    /// How a plugin's code is called: plugin, implementation, method and arguments; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn add(&self, def: OperationDef) {
        let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
        defs.retain(|d| d.plugin != def.plugin || d.id != def.id);
        defs.push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
        defs.retain(|d| &d.plugin != plugin);
    }

    /// Tells the plugins that `paths` are about to be deleted. One that fails or takes too long
    /// does not keep the user from deleting.
    pub fn deleting(&self, paths: &[PathBuf]) {
        let Some(caller) = self.caller.get() else {
            return;
        };
        let defs = self.defs.read().unwrap_or_else(|p| p.into_inner()).clone();
        let args = json!({ "paths": paths });
        for def in defs {
            if let Err(error) = caller(&def.plugin, &def.implementation, "deleting", &args) {
                tracing::warn!(plugin = %def.plugin, %error, "a plugin missed files being deleted");
            }
        }
    }
}

#[cfg(test)]
#[path = "file_operations_test.rs"]
mod tests;
