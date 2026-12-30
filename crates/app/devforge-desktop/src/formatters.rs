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
//!
//! Where the project says how the file is indented (see `file_styles.rs`) the arguments also
//! have `indentation` (`{tabs?, size?, tabWidth?}`), which goes before the formatter's settings.
//!
//! A formatter of another style for files that have one already says `first = true`: it is
//! asked before the others and answers `{pass: true}` to leave the file to them, such as when
//! its settings do not turn it on.

use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_core::DocumentId;
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::documents::Documents;
use crate::file_styles::{FileStyles, Indentation};
use crate::sessions::{from_value, to_value};
use crate::structure::{Caller, ProviderDef, file_provider, pick};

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
pub struct Answer {
    /// The formatted text.
    pub text: Option<String>,
    /// Why the text was left as it was, a message of the plugin.
    pub reason: Option<String>,
    pass: bool,
}

/// A formatter as its plugin declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatterDef {
    pub provider: ProviderDef,
    /// Whether it is asked before the others, which it may leave a file to.
    pub first: bool,
}

/// A formatter extension of `plugin`.
pub fn formatter_def(plugin: &PluginId, payload: &serde_json::Value) -> Result<FormatterDef> {
    Ok(FormatterDef {
        provider: file_provider(FORMATTER_POINT, plugin, payload)?,
        first: payload["first"].as_bool().unwrap_or(false),
    })
}

#[derive(Default)]
pub struct Formatters {
    providers: RwLock<Vec<FormatterDef>>,
    caller: OnceLock<Box<Caller>>,
    styles: OnceLock<Arc<FileStyles>>,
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

    /// Tells formatters how files are indented, as `styles` says.
    pub fn set_styles(&self, styles: Arc<FileStyles>) {
        let _ = self.styles.set(styles);
    }

    pub fn add(&self, def: FormatterDef) {
        self.providers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.providers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.provider.plugin != plugin);
    }

    /// The formatters to ask for the file at `path`, in this order: the best match of those
    /// that come first, then that of the others.
    pub fn providers_for(&self, path: &Path) -> Vec<ProviderDef> {
        let providers = self.providers.read().unwrap_or_else(|p| p.into_inner());
        [true, false]
            .into_iter()
            .filter_map(|first| {
                let of: Vec<ProviderDef> = providers
                    .iter()
                    .filter(|d| d.first == first)
                    .map(|d| d.provider.clone())
                    .collect();
                pick(&of, path)
            })
            .collect()
    }

    /// What the formatter for the file at `path` makes of `text`, and which that is; `None` when
    /// no plugin formats the file.
    pub fn formatted(
        &self,
        path: &Path,
        version: u64,
        text: &str,
    ) -> Result<Option<(PluginId, Answer)>> {
        let mut args =
            json!({ "path": path.display().to_string(), "version": version, "text": text });
        let indentation = self
            .styles
            .get()
            .map(|styles| styles.of(path).indentation)
            .filter(|indentation| *indentation != Indentation::default());
        if let Some(indentation) = indentation {
            args["indentation"] = to_value(&indentation)?;
        }
        for provider in self.providers_for(path) {
            let caller = self
                .caller
                .get()
                .ok_or_else(|| Error::new("format.unavailable"))?;
            let answer = caller(&provider.plugin, &provider.implementation, FORMAT, &args)?;
            let answer: Answer = serde_json::from_value(answer).map_err(|e| {
                Error::new("format.answer-invalid")
                    .with("plugin", provider.plugin.as_str())
                    .with("reason", e.to_string())
            })?;
            if !answer.pass {
                return Ok(Some((provider.plugin, answer)));
            }
        }
        Ok(None)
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
        let text = snapshot.text.to_string();
        let Some((plugin, answer)) = self.formatted(&path, snapshot.version, &text)? else {
            return Ok(Formatted {
                changed: false,
                plugin: None,
                reason: None,
            });
        };
        let changed = match answer.text {
            Some(text) => documents
                .replace_text(id, snapshot.version, &text)?
                .is_some(),
            None => false,
        };
        Ok(Formatted {
            changed,
            plugin: Some(plugin),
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
