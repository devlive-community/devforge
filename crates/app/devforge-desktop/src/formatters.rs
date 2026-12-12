//! Formatting a document with a plugin's formatter.
//!
//! A plugin formats some files by contributing to [`FORMATTER_POINT`] with code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.formatter"]]
//! id = "sample"
//! extensions = [".sample"]
//! impl = "format"
//! ```
//!
//! The page asks `format/document` (`{id}`); the core picks the formatter for the document's
//! file (a whole-name match first, then the longest ending) and calls its `format` method with
//! `{path, version, text}`. The formatter answers `{text}`, the formatted text, or
//! `{reason}` when it does not format this text (such as a file with syntax errors), `reason`
//! a message of its own. The core replaces the document's text with the answer as one
//! undoable change (see [`Documents::replace_text`]).

use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_core::DocumentId;
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::documents::Documents;
use crate::sessions::{from_value, to_value};
use crate::structure::{Caller, ProviderDef, pick};

/// The platform's extension point for formatters.
pub const FORMATTER_POINT: &str = "org.devlive.devforge.platform.formatter";
/// The method a formatter answers.
pub const FORMAT: &str = "format";

/// What `format/document` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Formatted {
    /// Whether the text changed.
    pub changed: bool,
    /// The formatter, whose messages `reason` names; `None` when no plugin formats the file.
    pub plugin: Option<PluginId>,
    /// Why the formatter left the text as it was, a message of its own.
    pub reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Answer {
    text: Option<String>,
    reason: Option<String>,
}

#[derive(Default)]
pub struct Formatters {
    providers: RwLock<Vec<ProviderDef>>,
    caller: OnceLock<Box<Caller>>,
}

impl std::fmt::Debug for Formatters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Formatters")
            .field("providers", &self.providers)
            .finish_non_exhaustive()
    }
}

impl Formatters {
    /// How formatters' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &serde_json::Value) -> Result<serde_json::Value>
        + Send
        + Sync
        + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn add(&self, def: ProviderDef) {
        self.providers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.providers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.plugin != plugin);
    }

    /// The formatter for the file at `path`.
    pub fn provider_for(&self, path: &Path) -> Option<ProviderDef> {
        pick(
            &self.providers.read().unwrap_or_else(|p| p.into_inner()),
            path,
        )
    }

    /// Formats document `id` of `documents` with the formatter for its file.
    pub fn format(&self, documents: &Documents, id: DocumentId) -> Result<Formatted> {
        let snapshot = documents
            .manager()
            .snapshot(id)
            .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
        let path = snapshot
            .path
            .to_local()
            .unwrap_or_else(|| Path::new(snapshot.path.path()).to_path_buf());
        let Some(provider) = self.provider_for(&path) else {
            return Ok(Formatted {
                changed: false,
                plugin: None,
                reason: None,
            });
        };
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("format.unavailable"))?;
        let args = json!({
            "path": path.display().to_string(),
            "version": snapshot.version,
            "text": snapshot.text.to_string(),
        });
        let answer = caller(&provider.plugin, &provider.implementation, FORMAT, &args)?;
        let answer: Answer = serde_json::from_value(answer).map_err(|e| {
            Error::new("format.answer-invalid")
                .with("plugin", provider.plugin.as_str())
                .with("reason", e.to_string())
        })?;
        let changed = match answer.text {
            Some(text) => documents
                .replace_text(id, snapshot.version, &text)?
                .is_some(),
            None => false,
        };
        Ok(Formatted {
            changed,
            plugin: Some(provider.plugin),
            reason: answer.reason,
        })
    }

    /// Adds the `format/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, documents: &Arc<Documents>, router: &mut Router) -> Result<()> {
        let (this, documents) = (Arc::clone(self), Arc::clone(documents));
        router.request("format/document", move |params, _context| {
            let params: IdParams = from_value(params)?;
            to_value(&this.format(&documents, params.id)?)
        })?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: DocumentId,
}

#[cfg(test)]
#[path = "formatters_test.rs"]
mod tests;
