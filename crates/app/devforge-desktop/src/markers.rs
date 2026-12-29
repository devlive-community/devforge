//! Line markers: icons a plugin puts in the editor's gutter beside lines of a file, each leading
//! somewhere else, such as from where something is used to where it is declared. Clicking one
//! goes to its place, or lets the user pick one when it has several.
//!
//! A plugin marks files by contributing to [`MARKER_POINT`] with code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.lineMarker"]]
//! id = "sample"
//! impl = "markers"
//! extensions = [".sample"]     # optional: every file when left out
//! ```
//!
//! The page asks `markers/get` (`{id}`, a document). The core calls each marker provider of the
//! document's file, method `markers`, with `{path, text}` (the document as the editor has it),
//! which answers `{markers: [{line, icon?, tooltip, params?, targets: [{path, start, end}]}]}`:
//! `line` from 1, `icon` one of [`ICONS`] (else the first), `tooltip` a message of the plugin
//! with its `params`, and the places in UTF-8 bytes of their files (the open document, else the
//! file on disk). A provider that fails is left out, so one does not hide the others.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_core::DocumentId;
use devforge_lsp_bridge::features::Target;
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::documents::Documents;
use crate::language_services;
use crate::sessions::{from_value, to_value};

/// The platform's extension point for line markers.
pub const MARKER_POINT: &str = "org.devlive.devforge.platform.lineMarker";
/// The method a provider answers.
pub const MARKERS: &str = "markers";
/// The icons a marker may have; the first when it names none or another.
pub const ICONS: &[&str] = &["arrow-right", "arrow-up", "arrow-down", "leaf", "plug"];
/// The most markers one provider may give a file, and places one marker may have.
pub const MAX_MARKERS: usize = 100_000;
pub const MAX_TARGETS: usize = 1_000;

/// A contributed marker provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkerDef {
    pub plugin: PluginId,
    /// `<plugin>.<id>`.
    pub id: String,
    pub implementation: String,
    /// File name endings it marks, ignoring case; every file when empty.
    pub extensions: Vec<String>,
}

impl MarkerDef {
    fn marks(&self, path: &Path) -> bool {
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
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    extensions: Vec<String>,
}

/// A `lineMarker` extension of `plugin`.
pub fn marker_def(plugin: &PluginId, payload: &Value) -> Result<MarkerDef> {
    let parsed: Payload = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", MARKER_POINT)
            .with("reason", e.to_string())
    })?;
    Ok(MarkerDef {
        plugin: plugin.clone(),
        id: format!("{plugin}.{}", parsed.id),
        implementation: parsed.implementation,
        extensions: parsed.extensions,
    })
}

/// One marker, as the page shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineMarker {
    /// From 1.
    pub line: u32,
    pub icon: String,
    /// Whose messages `tooltip` names.
    pub plugin: PluginId,
    pub tooltip: String,
    pub params: Map<String, Value>,
    pub targets: Vec<Target>,
}

#[derive(Debug, Deserialize)]
struct RawMarker {
    line: u32,
    #[serde(default)]
    icon: Option<String>,
    tooltip: String,
    #[serde(default)]
    params: Map<String, Value>,
    targets: Value,
}

#[derive(Debug, Deserialize)]
struct Answer {
    markers: Vec<RawMarker>,
}

/// The markers of `def`'s `answer`, places looked up with `text_of`; markers left without
/// places are dropped.
pub fn markers_of(
    def: &MarkerDef,
    answer: Value,
    text_of: &dyn Fn(&Path) -> Option<String>,
) -> Result<Vec<LineMarker>> {
    let invalid = |reason: String| {
        Error::new("markers.answer-invalid")
            .with("plugin", def.plugin.as_str())
            .with("reason", reason)
    };
    let answer: Answer = serde_json::from_value(answer).map_err(|e| invalid(e.to_string()))?;
    if answer.markers.len() > MAX_MARKERS {
        return Err(invalid(format!("more than {MAX_MARKERS} markers")));
    }
    let mut out = Vec::new();
    for raw in answer.markers {
        if raw.line == 0 {
            return Err(invalid("lines are counted from 1".into()));
        }
        let mut targets = language_services::targets(&def.plugin, &raw.targets, text_of)?;
        targets.truncate(MAX_TARGETS);
        if targets.is_empty() {
            continue;
        }
        let icon = raw
            .icon
            .filter(|icon| ICONS.contains(&icon.as_str()))
            .unwrap_or_else(|| ICONS[0].to_string());
        out.push(LineMarker {
            line: raw.line,
            icon,
            plugin: def.plugin.clone(),
            tooltip: raw.tooltip,
            params: raw.params,
            targets,
        });
    }
    Ok(out)
}

type Caller = dyn Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync;

#[derive(Default)]
pub struct Markers {
    defs: RwLock<Vec<MarkerDef>>,
    caller: OnceLock<Box<Caller>>,
}

impl std::fmt::Debug for Markers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Markers")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

impl Markers {
    /// How providers' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn add(&self, def: MarkerDef) {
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

    /// The markers of the file at `path` whose text is `text`.
    pub fn markers(
        &self,
        path: &Path,
        text: &str,
        text_of: &dyn Fn(&Path) -> Option<String>,
    ) -> Vec<LineMarker> {
        let defs: Vec<MarkerDef> = self
            .defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|def| def.marks(path))
            .cloned()
            .collect();
        let Some(caller) = self.caller.get() else {
            return Vec::new();
        };
        let args = json!({ "path": path.display().to_string(), "text": text });
        let mut out = Vec::new();
        for def in defs {
            let found = caller(&def.plugin, &def.implementation, MARKERS, &args)
                .and_then(|answer| markers_of(&def, answer, text_of));
            match found {
                Ok(found) => out.extend(found),
                Err(error) => eprintln!("markers: {} gave none: {error}", def.id),
            }
        }
        out.sort_by_key(|marker| marker.line);
        out
    }

    /// The markers of document `id`.
    pub fn get(&self, documents: &Documents, id: DocumentId) -> Result<Vec<LineMarker>> {
        let snapshot = documents
            .manager()
            .snapshot(id)
            .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
        let path: PathBuf = snapshot
            .path
            .to_local()
            .unwrap_or_else(|| Path::new(snapshot.path.path()).to_path_buf());
        let text = snapshot.text.to_string();
        let text_of = |file: &Path| {
            if file == path {
                return Some(text.clone());
            }
            documents
                .text_of(file)
                .or_else(|| std::fs::read_to_string(file).ok())
        };
        Ok(self.markers(&path, &text, &text_of))
    }

    /// Adds the `markers/get` method to `router`.
    pub fn serve(self: &Arc<Self>, documents: &Arc<Documents>, router: &mut Router) -> Result<()> {
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("markers/get", move |params, _context| {
            let params: GetParams = from_value(params)?;
            to_value(&this.get(&docs, params.id)?)
        })?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct GetParams {
    id: DocumentId,
}

#[cfg(test)]
#[path = "markers_test.rs"]
mod tests;
