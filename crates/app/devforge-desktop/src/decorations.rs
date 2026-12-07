//! Decorations: what the core lays over a document's text, such as semantic highlighting and
//! diagnostics.
//!
//! Every producer (a language service, a plugin) owns a layer of a document and replaces it as
//! a whole, computed on one version of the text. The core converts the byte ranges producers
//! work in to the UTF-16 offsets of the page and tells every session; an editor takes a layer
//! made for the version it has confirmed and maps it over the typing the core has not seen yet.
//! A layer for an older version is dropped by the editor: its producer sends a new one.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use devforge_base::Result;
use devforge_core::{DocumentId, DocumentSnapshot};
use devforge_protocol::{Endpoint, Router};
use devforge_text::TextRange;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::sessions::{Listeners, from_value, lock, to_value};

/// Sent to every session when a layer is replaced or cleared.
pub const CHANGED: &str = "decorations/changed";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

/// A highlighted range, in UTF-16 offsets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Highlight {
    pub from: usize,
    pub to: usize,
    /// A token kind such as `keyword`, `string` or `type`; the theme colors it.
    pub style: String,
}

/// A problem in a range, in UTF-16 offsets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub from: usize,
    pub to: usize,
    pub severity: Severity,
    pub message: String,
    /// Who reported it, e.g. `java`.
    pub source: Option<String>,
    /// The producer's code for the problem.
    pub code: Option<String>,
}

/// A diagnostic as a producer reports it, in byte ranges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByteDiagnostic {
    pub range: TextRange,
    pub severity: Severity,
    pub message: String,
    pub source: Option<String>,
    pub code: Option<String>,
}

/// One layer of one document, as `decorations/changed` and `decorations/get` carry it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerParams {
    pub id: DocumentId,
    pub layer: String,
    /// The document version the offsets refer to.
    pub version: u64,
    pub highlights: Vec<Highlight>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdParams {
    id: DocumentId,
}

#[derive(Debug, Default)]
pub struct Decorations {
    layers: Mutex<BTreeMap<(DocumentId, String), LayerParams>>,
    listeners: Listeners,
}

impl Decorations {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces `layer` of the document `snapshot` belongs to, computed on that snapshot.
    pub fn set(
        &self,
        snapshot: &DocumentSnapshot,
        layer: &str,
        highlights: &[(TextRange, String)],
        diagnostics: &[ByteDiagnostic],
    ) -> Result<()> {
        let text = &snapshot.text;
        let utf16 = |range: TextRange| -> Result<(usize, usize)> {
            Ok((
                text.utf16_of_offset(range.start())?,
                text.utf16_of_offset(range.end())?,
            ))
        };
        let highlights = highlights
            .iter()
            .map(|(range, style)| {
                let (from, to) = utf16(*range)?;
                Ok(Highlight {
                    from,
                    to,
                    style: style.clone(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let diagnostics = diagnostics
            .iter()
            .map(|diagnostic| {
                let (from, to) = utf16(diagnostic.range)?;
                Ok(Diagnostic {
                    from,
                    to,
                    severity: diagnostic.severity,
                    message: diagnostic.message.clone(),
                    source: diagnostic.source.clone(),
                    code: diagnostic.code.clone(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let params = LayerParams {
            id: snapshot.id,
            layer: layer.to_string(),
            version: snapshot.version,
            highlights,
            diagnostics,
        };
        lock(&self.layers).insert((snapshot.id, layer.to_string()), params.clone());
        self.listeners.notify(CHANGED, to_value(&params)?);
        Ok(())
    }

    /// Removes `layer` of document `id`.
    pub fn clear(&self, id: DocumentId, layer: &str) {
        let removed = lock(&self.layers).remove(&(id, layer.to_string()));
        if let Some(removed) = removed {
            self.listeners.notify(
                CHANGED,
                json!({
                    "id": id,
                    "layer": layer,
                    "version": removed.version,
                    "highlights": [],
                    "diagnostics": [],
                }),
            );
        }
    }

    /// Every layer of document `id`.
    pub fn get(&self, id: DocumentId) -> Vec<LayerParams> {
        lock(&self.layers)
            .iter()
            .filter(|((document, _), _)| *document == id)
            .map(|(_, params)| params.clone())
            .collect()
    }

    /// Drops the layers of a document that closed.
    pub fn forget(&self, id: DocumentId) {
        lock(&self.layers).retain(|(document, _), _| *document != id);
    }

    /// Tells the session behind `endpoint` about every change.
    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    /// Adds the `decorations/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("decorations/get", move |params, _context| {
            let params: IdParams = from_value(params)?;
            to_value(&this.get(params.id))
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "decorations_test.rs"]
mod tests;
