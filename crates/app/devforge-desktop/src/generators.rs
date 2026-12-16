//! Generating code (Code > Generate) with a plugin's code generator.
//!
//! A plugin generates code in some files by contributing to [`GENERATOR_POINT`] with code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.codeGenerator"]]
//! id = "sample"
//! extensions = [".sample"]
//! impl = "generate"
//! ```
//!
//! The page asks `generate/actions` (`{id, offset}`, `offset` in UTF-16). The core picks the
//! generator for the document's file (a whole-name match first, then the longest ending) and
//! calls its `generateActions` method with `{path, version, text, offset}` (`offset` in bytes).
//! It answers what it can generate there, in the order to list it:
//! `[{id, title, members?}]`. `title` is a message of its own; `members`, when there are
//! some to choose from, are `[{id, label, detail?, group?, selected?}]`: the user picks some
//! (those `selected` picked to begin with), and an action without `members` is run at once.
//!
//! The page then asks `generate/apply` (`{id, version, offset, action, members}`, `members`
//! the ids picked), and the core calls `generate` with `{path, version, text, offset, action,
//! members}`. The generator answers `{edits: [{start, end, text}], cursor?}`, edits in bytes
//! of the text it was given, in order and not overlapping, `cursor` in bytes of the text they
//! make; or `{reason}`, a message of its own, when it generated nothing. The core answers the
//! edits in UTF-16 (`{from, to, insert}`) for the page to make as one change, when the
//! document is still at `version`.

use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_core::{DocumentId, DocumentSnapshot};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::documents::Documents;
use crate::language_services::{byte_offset, utf16_offset};
use crate::sessions::{from_value, to_value};
use crate::structure::{Caller, ProviderDef, pick};

/// The platform's extension point for code generators.
pub const GENERATOR_POINT: &str = "org.devlive.devforge.platform.codeGenerator";
/// The method that lists what a generator can generate at an offset.
pub const ACTIONS: &str = "generateActions";
/// The method that generates.
pub const GENERATE: &str = "generate";

/// Something to choose for an action: a field to initialize, a method to override.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// What the member is listed under, such as the class declaring it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    pub selected: bool,
}

/// What a generator can generate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub id: String,
    /// A message of the generator's plugin.
    pub title: String,
    /// The members to choose from; `None` when there is nothing to choose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<Member>>,
}

/// What `generate/actions` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Actions {
    /// The version of the document the actions are for.
    pub version: u64,
    /// The generator, whose messages the titles are; `None` when no plugin generates code in
    /// the file.
    pub plugin: Option<PluginId>,
    pub actions: Vec<Action>,
}

/// A change to make, in UTF-16.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEdit {
    pub from: usize,
    pub to: usize,
    pub insert: String,
}

/// What `generate/apply` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Generated {
    /// The version the edits are for: when the document has moved on, it is that version and
    /// there are no edits.
    pub version: u64,
    pub plugin: Option<PluginId>,
    pub edits: Vec<TextEdit>,
    /// Where to put the cursor once the edits are made, in UTF-16 of the text they make.
    pub cursor: Option<usize>,
    /// Why nothing was generated, a message of the generator's.
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawEdit {
    start: usize,
    end: usize,
    text: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Answer {
    edits: Vec<RawEdit>,
    cursor: Option<usize>,
    reason: Option<String>,
}

#[derive(Default)]
pub struct Generators {
    providers: RwLock<Vec<ProviderDef>>,
    caller: OnceLock<Box<Caller>>,
}

impl std::fmt::Debug for Generators {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Generators")
            .field("providers", &self.providers)
            .finish_non_exhaustive()
    }
}

fn invalid(plugin: &PluginId, reason: impl ToString) -> Error {
    Error::new("generate.answer-invalid")
        .with("plugin", plugin.as_str())
        .with("reason", reason.to_string())
}

impl Generators {
    /// How generators' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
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

    /// The generator for the file at `path`.
    pub fn provider_for(&self, path: &Path) -> Option<ProviderDef> {
        pick(
            &self.providers.read().unwrap_or_else(|p| p.into_inner()),
            path,
        )
    }

    /// The document `id`, its file's path, and the generator for it.
    fn target(
        &self,
        documents: &Documents,
        id: DocumentId,
    ) -> Result<(DocumentSnapshot, String, Option<ProviderDef>)> {
        let snapshot = documents
            .manager()
            .snapshot(id)
            .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
        let path = snapshot
            .path
            .to_local()
            .unwrap_or_else(|| Path::new(snapshot.path.path()).to_path_buf());
        let provider = self.provider_for(&path);
        Ok((snapshot, path.display().to_string(), provider))
    }

    fn call(&self, provider: &ProviderDef, method: &str, args: &Value) -> Result<Value> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("generate.unavailable"))?;
        caller(&provider.plugin, &provider.implementation, method, args)
    }

    /// What can be generated at the UTF-16 `offset` of document `id`.
    pub fn actions(&self, documents: &Documents, id: DocumentId, offset: usize) -> Result<Actions> {
        let (snapshot, path, provider) = self.target(documents, id)?;
        let Some(provider) = provider else {
            return Ok(Actions {
                version: snapshot.version,
                plugin: None,
                actions: Vec::new(),
            });
        };
        let text = snapshot.text.to_string();
        let args = json!({
            "path": path,
            "version": snapshot.version,
            "offset": byte_offset(&text, offset),
            "text": text,
        });
        let answer = self.call(&provider, ACTIONS, &args)?;
        let actions: Vec<Action> = match answer {
            Value::Null => Vec::new(),
            answer => serde_json::from_value(answer).map_err(|e| invalid(&provider.plugin, e))?,
        };
        Ok(Actions {
            version: snapshot.version,
            plugin: Some(provider.plugin),
            actions,
        })
    }

    /// Generates `action` with `members` at the UTF-16 `offset` of document `id`, when it is
    /// still at `version`.
    pub fn generate(&self, documents: &Documents, params: &ApplyParams) -> Result<Generated> {
        let (snapshot, path, provider) = self.target(documents, params.id)?;
        let nothing = |plugin: Option<PluginId>| Generated {
            version: snapshot.version,
            plugin,
            edits: Vec::new(),
            cursor: None,
            reason: None,
        };
        let Some(provider) = provider else {
            return Ok(nothing(None));
        };
        if snapshot.version != params.version {
            return Ok(nothing(Some(provider.plugin)));
        }
        let text = snapshot.text.to_string();
        let args = json!({
            "path": path,
            "version": snapshot.version,
            "offset": byte_offset(&text, params.offset),
            "action": params.action,
            "members": params.members,
            "text": text,
        });
        let answer = self.call(&provider, GENERATE, &args)?;
        let answer: Answer =
            serde_json::from_value(answer).map_err(|e| invalid(&provider.plugin, e))?;
        let (edits, made) = utf16_edits(&text, &answer.edits)
            .ok_or_else(|| invalid(&provider.plugin, "edits out of order or not in the text"))?;
        let cursor = answer.cursor.and_then(|at| utf16_offset(&made, at));
        Ok(Generated {
            version: snapshot.version,
            plugin: Some(provider.plugin),
            edits,
            cursor,
            reason: answer.reason,
        })
    }

    /// Adds the `generate/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, documents: &Arc<Documents>, router: &mut Router) -> Result<()> {
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("generate/actions", move |params, _context| {
            let params: ActionsParams = from_value(params)?;
            to_value(&this.actions(&docs, params.id, params.offset)?)
        })?;
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("generate/apply", move |params, _context| {
            let params: ApplyParams = from_value(params)?;
            to_value(&this.generate(&docs, &params)?)
        })?;
        Ok(())
    }
}

/// `edits` of `text` in UTF-16, with the text they make; `None` when one is out of order,
/// overlaps the one before or is not on character boundaries of `text`.
fn utf16_edits(text: &str, edits: &[RawEdit]) -> Option<(Vec<TextEdit>, String)> {
    let mut made = String::with_capacity(text.len());
    let mut at = 0;
    let mut found = Vec::with_capacity(edits.len());
    for edit in edits {
        if edit.start < at || edit.end < edit.start {
            return None;
        }
        made.push_str(text.get(at..edit.start)?);
        text.get(edit.start..edit.end)?;
        made.push_str(&edit.text);
        found.push(TextEdit {
            from: utf16_offset(text, edit.start)?,
            to: utf16_offset(text, edit.end)?,
            insert: edit.text.clone(),
        });
        at = edit.end;
    }
    made.push_str(text.get(at..)?);
    Some((found, made))
}

#[derive(Debug, Deserialize)]
struct ActionsParams {
    id: DocumentId,
    offset: usize,
}

/// What `generate/apply` is asked.
#[derive(Debug, Clone, Deserialize)]
pub struct ApplyParams {
    pub id: DocumentId,
    pub version: u64,
    pub offset: usize,
    pub action: String,
    #[serde(default)]
    pub members: Vec<String>,
}

#[cfg(test)]
#[path = "generators_test.rs"]
mod tests;
