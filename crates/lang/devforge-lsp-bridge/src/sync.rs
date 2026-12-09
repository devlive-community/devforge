//! A document as a language server knows it, kept in step with the editor's: opened, changed
//! (whole or by the changed ranges, as the server asks), closed.

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::lines::LineIndex;

/// How the server wants changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncKind {
    /// It does not follow documents.
    None,
    /// The whole text after each change.
    Full,
    /// The changed ranges.
    Incremental,
}

/// The server's choice, from its `capabilities`.
pub fn sync_kind(capabilities: &Value) -> SyncKind {
    let sync = &capabilities["textDocumentSync"];
    let kind = sync.as_u64().or_else(|| sync["change"].as_u64());
    match kind {
        Some(1) => SyncKind::Full,
        Some(2) => SyncKind::Incremental,
        _ => SyncKind::None,
    }
}

/// Whether the server wants to hear of saves.
pub fn wants_saves(capabilities: &Value) -> bool {
    let save = &capabilities["textDocumentSync"]["save"];
    save.as_bool().unwrap_or(save.is_object())
}

/// A change of the editor's: the UTF-16 range `from..to` of the text before it replaced by
/// `insert`. The changes of one edit do not overlap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub from: usize,
    pub to: usize,
    pub insert: String,
}

/// The byte index of UTF-16 offset `offset` in `text`.
fn byte_of(text: &str, offset: usize) -> Result<usize> {
    let mut units = 0;
    for (index, c) in text.char_indices() {
        if units == offset {
            return Ok(index);
        }
        units += c.len_utf16();
        if units > offset {
            return Err(Error::new("lsp.change.inside-character").with("offset", offset));
        }
    }
    if units == offset {
        Ok(text.len())
    } else {
        Err(Error::new("lsp.change.out-of-bounds").with("offset", offset))
    }
}

/// One open document.
#[derive(Debug, Clone)]
pub struct SyncedDocument {
    uri: String,
    language_id: String,
    version: i64,
    text: String,
    lines: LineIndex,
}

impl SyncedDocument {
    pub fn new(uri: String, language_id: String, version: i64, text: String) -> Self {
        let lines = LineIndex::new(&text);
        Self {
            uri,
            language_id,
            version,
            text,
            lines,
        }
    }

    pub fn uri(&self) -> &str {
        &self.uri
    }

    pub fn version(&self) -> i64 {
        self.version
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn lines(&self) -> &LineIndex {
        &self.lines
    }

    /// `textDocument/didOpen`'s params.
    pub fn open_params(&self) -> Value {
        json!({ "textDocument": {
            "uri": self.uri,
            "languageId": self.language_id,
            "version": self.version,
            "text": self.text,
        } })
    }

    /// `textDocument/didClose`'s params.
    pub fn close_params(&self) -> Value {
        json!({ "textDocument": { "uri": self.uri } })
    }

    /// `textDocument/didSave`'s params.
    pub fn save_params(&self) -> Value {
        json!({ "textDocument": { "uri": self.uri } })
    }

    /// Applies `changes` (all on the text before them), which make the document `version`,
    /// and gives `textDocument/didChange`'s params in the way `kind` asks for; none for a
    /// server that does not follow documents.
    pub fn change(
        &mut self,
        version: i64,
        changes: &[Change],
        kind: SyncKind,
    ) -> Result<Option<Value>> {
        let mut ordered: Vec<&Change> = changes.iter().collect();
        // From the last to the first: each change leaves the ranges before it where they were,
        // in offsets and in lines alike, so all are measured on the text before the edit.
        ordered.sort_by(|a, b| b.from.cmp(&a.from).then(b.to.cmp(&a.to)));
        let mut text = self.text.clone();
        let mut ranges = Vec::with_capacity(ordered.len());
        for change in &ordered {
            if change.from > change.to {
                return Err(Error::new("lsp.change.invalid")
                    .with("from", change.from)
                    .with("to", change.to));
            }
            let (start, end) = (
                byte_of(&self.text, change.from)?,
                byte_of(&self.text, change.to)?,
            );
            text.replace_range(start..end, &change.insert);
            ranges.push(json!({
                "range": self.lines.range(change.from, change.to),
                "text": change.insert,
            }));
        }
        self.text = text;
        self.lines = LineIndex::new(&self.text);
        self.version = version;
        let content_changes = match kind {
            SyncKind::None => return Ok(None),
            SyncKind::Full => vec![json!({ "text": self.text })],
            SyncKind::Incremental => ranges,
        };
        Ok(Some(json!({
            "textDocument": { "uri": self.uri, "version": version },
            "contentChanges": content_changes,
        })))
    }

    /// Replaces the whole text (the editor's and the server's views parted).
    pub fn reset(&mut self, version: i64, text: String, kind: SyncKind) -> Option<Value> {
        let whole = Change {
            from: 0,
            to: self.lines.len(),
            insert: text,
        };
        self.change(version, &[whole], kind).ok().flatten()
    }
}

#[cfg(test)]
#[path = "sync_test.rs"]
mod tests;
