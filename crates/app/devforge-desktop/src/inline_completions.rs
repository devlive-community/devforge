//! Inline completions: text a plugin suggests at the cursor, which the editor shows in gray
//! until the user accepts it (Tab) or types past it.
//!
//! A plugin suggests text for some files by contributing to [`INLINE_COMPLETION_POINT`] with
//! code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.inlineCompletionProvider"]]
//! id = "fim"
//! impl = "inline"
//! priority = 10            # higher is asked first; 0 by default
//! extensions = [".java"]   # with no endings or names, every file
//! ```
//!
//! The page asks `inline/complete` (`{id, version, offset, request, workspace?}`, `offset` in
//! UTF-16 of `version`) once typing pauses, and `inline/cancel` (`{request}`) when the user typed on.
//! The core asks the providers for the document's file from the highest priority down and
//! answers with the first one's suggestion, or `null` when none had one or the document moved
//! past `version`. A provider's `complete` method gets `{path, workspace, version, offset,
//! prefix, suffix}` (the text before and after the cursor, cut to a window around it) and answers
//! `{items: [{text, range?}], final?}`; the first item that changes something is taken. An item
//! with `range` (`{start, end}`, UTF-16 offsets of the text at `version`) is an edit elsewhere,
//! such as the next place to change after the user's last edit: `text` replaces that range
//! (empty deletes it); one without goes in at the cursor. A provider answering
//! `final: true` with no text has decided there is nothing to suggest, and the providers after
//! it are not asked (so a model is not asked twice for the same place). A provider that fails
//! is passed over, so one broken plugin does not take the suggestions of the others away.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use devforge_base::path::file_name_is;
use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_core::DocumentId;
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::documents::Documents;
use crate::sessions::{from_value, to_value};

/// The platform's extension point for inline completions.
pub const INLINE_COMPLETION_POINT: &str = "org.devlive.devforge.platform.inlineCompletionProvider";
/// The method a provider answers.
pub const COMPLETE: &str = "complete";
/// How long a provider may take: a suggestion later than this is no longer wanted.
const COMPLETE_TIMEOUT: Duration = Duration::from_secs(10);
/// The most text before and after the cursor a provider is given, in characters.
const PREFIX_CHARS: usize = 12_000;
const SUFFIX_CHARS: usize = 4_000;

/// A provider a plugin contributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineProviderDef {
    pub plugin: PluginId,
    pub implementation: String,
    pub priority: i32,
    /// File name endings, such as `.java`, matched ignoring case; with no `filenames` either,
    /// every file.
    pub extensions: Vec<String>,
    /// Whole file names, matched ignoring case.
    pub filenames: Vec<String>,
}

impl InlineProviderDef {
    fn serves(&self, path: &Path) -> bool {
        let path = &*devforge_base::path::treated(path);
        if self.extensions.is_empty() && self.filenames.is_empty() {
            return true;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
            return false;
        };
        self.filenames.iter().any(|f| file_name_is(f, &name))
            || self.extensions.iter().any(|e| {
                let e = e.to_lowercase();
                name.len() > e.len() && name.ends_with(&e)
            })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    #[allow(dead_code)]
    id: String,
    #[serde(rename = "impl")]
    implementation: String,
    #[serde(default)]
    priority: i32,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    filenames: Vec<String>,
}

/// An `inlineCompletionProvider` extension of `plugin`.
pub fn provider_def(plugin: &PluginId, payload: &Value) -> Result<InlineProviderDef> {
    let parsed: Payload = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", INLINE_COMPLETION_POINT)
            .with("reason", e.to_string())
    })?;
    Ok(InlineProviderDef {
        plugin: plugin.clone(),
        implementation: parsed.implementation,
        priority: parsed.priority,
        extensions: parsed.extensions,
        filenames: parsed.filenames,
    })
}

/// A suggestion, for the version it was asked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    pub text: String,
    /// The plugin that suggested it.
    pub plugin: PluginId,
    /// What `text` replaces, for an edit elsewhere than at the cursor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<Span>,
}

/// A range of a document's text, in UTF-16 offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Answer {
    items: Vec<Item>,
    /// Nothing to suggest, and no other provider should look.
    #[serde(rename = "final")]
    last: bool,
}

#[derive(Debug, Deserialize)]
struct Item {
    #[serde(default)]
    range: Option<Span>,
    text: String,
}

type Caller = dyn Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value> + Send + Sync;

#[derive(Default)]
pub struct InlineCompletions {
    providers: RwLock<Vec<InlineProviderDef>>,
    caller: OnceLock<Box<Caller>>,
    /// The requests being answered, by the page's name for them, each with its number.
    running: Mutex<HashMap<String, (u64, CancellationToken)>>,
    asked: AtomicU64,
}

impl std::fmt::Debug for InlineCompletions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InlineCompletions")
            .field("providers", &self.providers)
            .finish_non_exhaustive()
    }
}

/// `text` cut to its last `chars` characters.
fn last_chars(text: &str, chars: usize) -> &str {
    match text.char_indices().rev().nth(chars.saturating_sub(1)) {
        Some((at, _)) if chars > 0 => &text[at..],
        _ if chars == 0 => "",
        _ => text,
    }
}

/// `text` cut to its first `chars` characters.
fn first_chars(text: &str, chars: usize) -> &str {
    match text.char_indices().nth(chars) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

impl InlineCompletions {
    /// How providers' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value, Duration) -> Result<Value>
        + Send
        + Sync
        + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn add(&self, def: InlineProviderDef) {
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

    /// The providers for the file at `path`, the one to ask first first.
    pub fn providers_for(&self, path: &Path) -> Vec<InlineProviderDef> {
        let mut found: Vec<InlineProviderDef> = self
            .providers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|def| def.serves(path))
            .cloned()
            .collect();
        found.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.plugin.as_str().cmp(b.plugin.as_str()))
        });
        found
    }

    /// The suggestion at `offset` (UTF-16) of document `id` at `version`; `None` when no
    /// provider has one, the document moved on or `token` was cancelled.
    pub fn complete(
        &self,
        documents: &Documents,
        id: DocumentId,
        version: u64,
        offset: usize,
        workspace: Option<&Path>,
        token: &CancellationToken,
    ) -> Result<Option<Suggestion>> {
        let snapshot = documents
            .manager()
            .snapshot(id)
            .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
        if snapshot.version != version {
            return Ok(None);
        }
        let path = snapshot
            .path
            .to_local()
            .unwrap_or_else(|| Path::new(snapshot.path.path()).to_path_buf());
        let providers = self.providers_for(&path);
        if providers.is_empty() {
            return Ok(None);
        }
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("inline.unavailable"))?;
        let at = snapshot.text.offset_of_utf16(offset)?.to_usize();
        let text = snapshot.text.to_string();
        let args = json!({
            "path": path.display().to_string(),
            "workspace": workspace.map(|w| w.display().to_string()),
            "version": version,
            "offset": offset,
            "prefix": last_chars(&text[..at], PREFIX_CHARS),
            "suffix": first_chars(&text[at..], SUFFIX_CHARS),
        });
        for provider in providers {
            if token.is_cancelled() {
                return Ok(None);
            }
            let answer = caller(
                &provider.plugin,
                &provider.implementation,
                COMPLETE,
                &args,
                COMPLETE_TIMEOUT,
            )
            .and_then(|answer| {
                serde_json::from_value::<Answer>(answer).map_err(|e| {
                    Error::new("inline.answer-invalid")
                        .with("plugin", provider.plugin.as_str())
                        .with("reason", e.to_string())
                })
            });
            match answer {
                Ok(answer) => {
                    // A range past the text, or backwards, is no edit of this text.
                    let fits = |span: &Span| {
                        span.start <= span.end && snapshot.text.offset_of_utf16(span.end).is_ok()
                    };
                    let found = answer.items.into_iter().find(|item| match &item.range {
                        Some(span) => {
                            fits(span) && (span.start < span.end || !item.text.is_empty())
                        }
                        None => !item.text.is_empty(),
                    });
                    if let Some(item) = found {
                        if token.is_cancelled() {
                            return Ok(None);
                        }
                        return Ok(Some(Suggestion {
                            text: item.text,
                            plugin: provider.plugin,
                            range: item.range,
                        }));
                    }
                    if answer.last {
                        return Ok(None);
                    }
                }
                Err(error) => tracing::warn!(
                    plugin = provider.plugin.as_str(),
                    code = error.code(),
                    %error,
                    "an inline completion provider failed"
                ),
            }
        }
        Ok(None)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, (u64, CancellationToken)>> {
        self.running.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Adds the `inline/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, documents: &Arc<Documents>, router: &mut Router) -> Result<()> {
        let (this, documents) = (Arc::clone(self), Arc::clone(documents));
        router.request("inline/complete", move |params, _context| {
            let params: CompleteParams = from_value(params)?;
            let token = CancellationToken::new();
            let number = this.asked.fetch_add(1, Ordering::Relaxed);
            // A request of the same name replaces the one before it.
            if let Some((_, before)) = this
                .lock()
                .insert(params.request.clone(), (number, token.clone()))
            {
                before.cancel();
            }
            let found = this.complete(
                &documents,
                params.id,
                params.version,
                params.offset,
                params.workspace.as_deref(),
                &token,
            );
            {
                let mut running = this.lock();
                if running
                    .get(&params.request)
                    .is_some_and(|(n, _)| *n == number)
                {
                    running.remove(&params.request);
                }
            }
            to_value(&found?)
        })?;
        let this = Arc::clone(self);
        router.request("inline/cancel", move |params, _context| {
            let params: CancelParams = from_value(params)?;
            if let Some((_, token)) = this.lock().remove(&params.request) {
                token.cancel();
            }
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct CompleteParams {
    id: DocumentId,
    version: u64,
    offset: usize,
    request: String,
    #[serde(default)]
    workspace: Option<std::path::PathBuf>,
}

#[derive(Debug, Deserialize)]
struct CancelParams {
    request: String,
}

#[cfg(test)]
#[path = "inline_completions_test.rs"]
mod tests;
