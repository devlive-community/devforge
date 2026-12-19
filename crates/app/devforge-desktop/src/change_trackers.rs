//! Change trackers: what a file was before it was changed (its version in a version control
//! system's staging area, say), so the editor marks the lines changed since beside the line
//! numbers, and can put a change back or stage it.
//!
//! A plugin tracks changes by contributing to [`TRACKER_POINT`] with code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.changeTracker"]]
//! id = "sample"
//! title = "tracker.sample"   # a message of the plugin naming what the file is compared with
//! impl = "changes"
//! staging = true             # optional: whether it can stage a change (answers `stage`)
//! ```
//!
//! The page asks `changes/base` (`{id}`, a document): the core calls each tracker's `base`
//! method with `{path}` until one answers `{text}` with a text (`null` when it does not track
//! the file), and answers `{tracker, plugin, title, text, staging}`, or `null` when none
//! tracks it. The editor compares the text with the document as it is edited.
//!
//! `changes/stage` (`{id, tracker, text}`) calls the tracker's `stage` method with
//! `{path, text}`: `text` is the file as it is to be staged, the base with the changes chosen
//! put in.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_core::DocumentId;
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::documents::Documents;
use crate::sessions::{from_value, to_value};

/// The platform's extension point for change trackers.
pub const TRACKER_POINT: &str = "org.devlive.devforge.platform.changeTracker";
/// The method answering what a file was.
pub const BASE: &str = "base";
/// The method staging a file's text.
pub const STAGE: &str = "stage";
/// The longest base text an answer may give, in bytes.
pub const MAX_TEXT: usize = 32 * 1024 * 1024;

/// A contributed tracker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackerDef {
    pub plugin: PluginId,
    /// `<plugin>.<id>`.
    pub id: String,
    /// A message of the plugin naming what files are compared with.
    pub title: String,
    pub implementation: String,
    /// Whether it answers `stage`.
    pub staging: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Payload {
    id: String,
    title: String,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    staging: bool,
}

/// A `changeTracker` extension of `plugin`.
pub fn tracker_def(plugin: &PluginId, payload: &Value) -> Result<TrackerDef> {
    let parsed: Payload = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", TRACKER_POINT)
            .with("reason", e.to_string())
    })?;
    Ok(TrackerDef {
        plugin: plugin.clone(),
        id: format!("{plugin}.{}", parsed.id),
        title: parsed.title,
        implementation: parsed.implementation,
        staging: parsed.staging,
    })
}

/// What `changes/base` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Base {
    pub tracker: String,
    /// The tracker's plugin, whose message `title` is.
    pub plugin: PluginId,
    pub title: String,
    pub text: String,
    pub staging: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct BaseAnswer {
    text: Option<String>,
}

type Caller = dyn Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync;

#[derive(Default)]
pub struct ChangeTrackers {
    defs: RwLock<Vec<TrackerDef>>,
    caller: OnceLock<Box<Caller>>,
}

impl std::fmt::Debug for ChangeTrackers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChangeTrackers")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

fn path_of(documents: &Documents, id: DocumentId) -> Result<PathBuf> {
    let snapshot = documents
        .manager()
        .snapshot(id)
        .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
    Ok(snapshot
        .path
        .to_local()
        .unwrap_or_else(|| Path::new(snapshot.path.path()).to_path_buf()))
}

impl ChangeTrackers {
    /// How trackers' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn add(&self, def: TrackerDef) {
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

    fn defs(&self) -> Vec<TrackerDef> {
        self.defs.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    fn call(&self, def: &TrackerDef, method: &str, args: &Value) -> Result<Value> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("changes.unavailable"))?;
        caller(&def.plugin, &def.implementation, method, args)
    }

    /// What the file at `path` was, as the first tracker tracking it says.
    pub fn base_of(&self, path: &Path) -> Result<Option<Base>> {
        let args = json!({ "path": path.display().to_string() });
        for def in self.defs() {
            let answer: BaseAnswer = serde_json::from_value(self.call(&def, BASE, &args)?)
                .map_err(|e| {
                    Error::new("changes.answer-invalid")
                        .with("plugin", def.plugin.as_str())
                        .with("reason", e.to_string())
                })?;
            let Some(text) = answer.text else { continue };
            if text.len() > MAX_TEXT {
                return Err(Error::new("changes.answer-invalid")
                    .with("plugin", def.plugin.as_str())
                    .with("reason", format!("a text over {MAX_TEXT} bytes")));
            }
            return Ok(Some(Base {
                tracker: def.id,
                plugin: def.plugin,
                title: def.title,
                text,
                staging: def.staging,
            }));
        }
        Ok(None)
    }

    /// Stages `text` as the file at `path` with `tracker`.
    pub fn stage_at(&self, path: &Path, tracker: &str, text: &str) -> Result<()> {
        let def = self
            .defs()
            .into_iter()
            .find(|def| def.id == tracker && def.staging)
            .ok_or_else(|| Error::new("changes.unknown").with("tracker", tracker))?;
        let args = json!({ "path": path.display().to_string(), "text": text });
        self.call(&def, STAGE, &args).map(|_| ())
    }

    /// Adds the `changes/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, documents: &Arc<Documents>, router: &mut Router) -> Result<()> {
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("changes/base", move |params, _context| {
            let params: BaseParams = from_value(params)?;
            to_value(&this.base_of(&path_of(&docs, params.id)?)?)
        })?;
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("changes/stage", move |params, _context| {
            let params: StageParams = from_value(params)?;
            this.stage_at(&path_of(&docs, params.id)?, &params.tracker, &params.text)?;
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct BaseParams {
    id: DocumentId,
}

#[derive(Debug, Deserialize)]
struct StageParams {
    id: DocumentId,
    tracker: String,
    text: String,
}

#[cfg(test)]
#[path = "change_trackers_test.rs"]
mod tests;
