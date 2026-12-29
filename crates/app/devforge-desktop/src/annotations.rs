//! Line annotations: text a plugin puts beside each line of a file in the editor's gutter, such
//! as who last changed the line and when.
//!
//! A plugin annotates files by contributing to [`ANNOTATOR_POINT`] with code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.lineAnnotator"]]
//! id = "sample"
//! title = "annotator.sample"   # a message of the plugin, naming it
//! impl = "annotate"
//! extensions = [".sample"]     # optional: every file when left out
//! inline = true                # optional: its lines say what to show after the current line
//! ```
//!
//! The page asks `annotations/list` (`{id}`, a document) for the annotators of the document's
//! file, then `annotations/get` (`{id, annotator}`). The core calls the annotator's `annotate`
//! method with `{path, text}` (the document as the editor has it, so the lines match), which
//! answers `{lines: [{line, text, tooltip?, inline?, key?}]}` (`line` from 1; lines with the same `key`
//! belong together, such as one commit's; `inline` is shown after the text of the line while the
//! cursor is on it) or `{reason}`, a message of its own saying why the
//! file has none.

use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_core::DocumentId;
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::documents::Documents;
use crate::sessions::{from_value, to_value};

/// The platform's extension point for line annotators.
pub const ANNOTATOR_POINT: &str = "org.devlive.devforge.platform.lineAnnotator";
/// The method an annotator answers.
pub const ANNOTATE: &str = "annotate";
/// The most lines an answer may annotate.
pub const MAX_LINES: usize = 1_000_000;

/// A contributed annotator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotatorDef {
    pub plugin: PluginId,
    /// `<plugin>.<id>`.
    pub id: String,
    /// A message of the plugin naming it.
    pub title: String,
    pub implementation: String,
    /// File name endings it annotates, ignoring case; every file when empty.
    pub extensions: Vec<String>,
    /// Whether its lines have something to show after the line the cursor is on.
    pub inline: bool,
}

impl AnnotatorDef {
    fn annotates(&self, path: &Path) -> bool {
        let path = &*devforge_base::path::treated(path);
        if self.extensions.is_empty() {
            return true;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        self.extensions
            .iter()
            .any(|ending| name.ends_with(&ending.to_lowercase()))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Payload {
    id: String,
    title: String,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    inline: bool,
}

/// A `lineAnnotator` extension of `plugin`.
pub fn annotator_def(plugin: &PluginId, payload: &Value) -> Result<AnnotatorDef> {
    let parsed: Payload = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", ANNOTATOR_POINT)
            .with("reason", e.to_string())
    })?;
    Ok(AnnotatorDef {
        plugin: plugin.clone(),
        id: format!("{plugin}.{}", parsed.id),
        title: parsed.title,
        implementation: parsed.implementation,
        extensions: parsed.extensions,
        inline: parsed.inline,
    })
}

/// An annotator as the page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnnotatorInfo {
    pub id: String,
    pub plugin: PluginId,
    pub title: String,
    pub inline: bool,
}

/// One line's annotation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineAnnotation {
    /// From 1.
    pub line: u32,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    /// Shown after the text of the line while the cursor is on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline: Option<String>,
    /// Lines with the same key belong together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// What `annotations/get` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Annotations {
    /// The annotator, whose messages `reason` names.
    pub plugin: PluginId,
    pub lines: Vec<LineAnnotation>,
    /// Why the file has none, a message of the annotator's plugin.
    pub reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Answer {
    lines: Vec<LineAnnotation>,
    reason: Option<String>,
}

type Caller = dyn Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync;

#[derive(Default)]
pub struct Annotators {
    defs: RwLock<Vec<AnnotatorDef>>,
    caller: OnceLock<Box<Caller>>,
}

impl std::fmt::Debug for Annotators {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Annotators")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

fn path_of(documents: &Documents, id: DocumentId) -> Result<(std::path::PathBuf, String)> {
    let snapshot = documents
        .manager()
        .snapshot(id)
        .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
    let path = snapshot
        .path
        .to_local()
        .unwrap_or_else(|| Path::new(snapshot.path.path()).to_path_buf());
    Ok((path, snapshot.text.to_string()))
}

impl Annotators {
    /// How annotators' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn add(&self, def: AnnotatorDef) {
        let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
        defs.retain(|known| known.id != def.id);
        defs.push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.defs
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.plugin != plugin);
    }

    /// The annotators of the file at `path`.
    pub fn for_path(&self, path: &Path) -> Vec<AnnotatorInfo> {
        self.defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|def| def.annotates(path))
            .map(|def| AnnotatorInfo {
                id: def.id.clone(),
                plugin: def.plugin.clone(),
                title: def.title.clone(),
                inline: def.inline,
            })
            .collect()
    }

    /// The annotators of document `id`'s file.
    pub fn list(&self, documents: &Documents, id: DocumentId) -> Result<Vec<AnnotatorInfo>> {
        let (path, _) = path_of(documents, id)?;
        Ok(self.for_path(&path))
    }

    /// Document `id` as `annotator` annotates it.
    pub fn get(
        &self,
        documents: &Documents,
        id: DocumentId,
        annotator: &str,
    ) -> Result<Annotations> {
        let (path, text) = path_of(documents, id)?;
        let def = self
            .defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|def| def.id == annotator && def.annotates(&path))
            .cloned()
            .ok_or_else(|| Error::new("annotations.unknown").with("annotator", annotator))?;
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("annotations.unavailable"))?;
        let args = json!({ "path": path.display().to_string(), "text": text });
        let answer = caller(&def.plugin, &def.implementation, ANNOTATE, &args)?;
        let invalid = |reason: String| {
            Error::new("annotations.answer-invalid")
                .with("plugin", def.plugin.as_str())
                .with("reason", reason)
        };
        let answer: Answer = serde_json::from_value(answer).map_err(|e| invalid(e.to_string()))?;
        if answer.lines.len() > MAX_LINES {
            return Err(invalid(format!("more than {MAX_LINES} lines")));
        }
        if answer.lines.iter().any(|line| line.line == 0) {
            return Err(invalid("lines are counted from 1".into()));
        }
        Ok(Annotations {
            plugin: def.plugin,
            lines: answer.lines,
            reason: answer.reason,
        })
    }

    /// Adds the `annotations/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, documents: &Arc<Documents>, router: &mut Router) -> Result<()> {
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("annotations/list", move |params, _context| {
            let params: ListParams = from_value(params)?;
            to_value(&this.list(&docs, params.id)?)
        })?;
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("annotations/get", move |params, _context| {
            let params: GetParams = from_value(params)?;
            to_value(&this.get(&docs, params.id, &params.annotator)?)
        })?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct ListParams {
    id: DocumentId,
}

#[derive(Debug, Deserialize)]
struct GetParams {
    id: DocumentId,
    annotator: String,
}

#[cfg(test)]
#[path = "annotations_test.rs"]
mod tests;
