//! Open documents: the authoritative, versioned text of every file being edited.
//!
//! Frontends and plugins change a document by sending edits against a version they have seen.
//! Every accepted change bumps the version and is published on [`DOCUMENT_CHANGED`] with the
//! exact edits, so views and language services update incrementally. Edits are recorded for
//! undo; saving writes the text back in the file's original encoding and line separators.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use devforge_base::{Error, Result};
use devforge_ext::{MessageBus, Topic};
use devforge_text::{TextBuffer, TextEdit, TextRange, TextSize};
use devforge_vfs::{
    DecodedText, TextFormat, Vfs, VfsPath, decode_text, decode_text_as, encode_text, told_by_bytes,
};
use serde::{Deserialize, Serialize};

use crate::undo::{UndoManager, UndoableAction};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DocumentId(pub u32);

impl fmt::Display for DocumentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "doc-{}", self.0)
    }
}

/// Why a document changed, so consumers can react differently (e.g. skip formatting on undo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EditOrigin {
    User,
    Plugin,
    Undo,
    Redo,
    Reload,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentChange {
    pub id: DocumentId,
    pub version: u64,
    /// Ranges are relative to the previous version.
    pub edits: Vec<TextEdit>,
    pub origin: EditOrigin,
}

pub const DOCUMENT_CHANGED: Topic<DocumentChange> = Topic::new("platform.documentChanged");

/// An immutable view of a document at one version; cheap to clone.
#[derive(Debug, Clone)]
pub struct DocumentSnapshot {
    pub id: DocumentId,
    pub path: VfsPath,
    pub version: u64,
    pub text: TextBuffer,
    pub format: TextFormat,
    pub dirty: bool,
    /// Some bytes could not be decoded; saving would replace them.
    pub lossy: bool,
}

struct Document {
    path: VfsPath,
    text: TextBuffer,
    version: u64,
    saved_version: u64,
    /// The text the file had when it was last read or written here.
    saved_text: TextBuffer,
    format: TextFormat,
    lossy: bool,
    open_count: usize,
    /// The encoding the user chose to read the file as; none when it is detected.
    encoding: Option<String>,
}

/// `bytes` as the encoding the user chose, else as the one they are found to have.
fn decoded(bytes: &[u8], chosen: Option<&str>, fallback: &str) -> DecodedText {
    chosen
        .and_then(|encoding| decode_text_as(bytes, encoding).ok())
        .unwrap_or_else(|| decode_text(bytes, fallback))
}

impl Document {
    fn snapshot(&self, id: DocumentId) -> DocumentSnapshot {
        DocumentSnapshot {
            id,
            path: self.path.clone(),
            version: self.version,
            text: self.text.clone(),
            format: self.format.clone(),
            dirty: self.version != self.saved_version,
            lossy: self.lossy,
        }
    }
}

#[derive(Default)]
struct State {
    documents: HashMap<DocumentId, Document>,
    by_path: HashMap<VfsPath, DocumentId>,
    next_id: u32,
}

pub struct DocumentManager {
    vfs: Arc<Vfs>,
    bus: Arc<MessageBus>,
    undo: UndoManager,
    state: Mutex<State>,
    me: Weak<DocumentManager>,
}

impl fmt::Debug for DocumentManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocumentManager").finish_non_exhaustive()
    }
}

fn unknown(id: DocumentId) -> Error {
    Error::new("document.unknown").with("document", id.to_string())
}

impl DocumentManager {
    pub fn new(vfs: Arc<Vfs>, bus: Arc<MessageBus>) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            vfs,
            bus,
            undo: UndoManager::new(),
            state: Mutex::new(State::default()),
            me: me.clone(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Opens `path` (or returns the already open document, counting the extra open).
    /// Undecodable bytes fall back to `fallback_encoding`.
    pub fn open(&self, path: &VfsPath, fallback_encoding: &str) -> Result<DocumentSnapshot> {
        self.open_as(path, None, fallback_encoding)
    }

    /// Opens `path` as [`open`](Self::open) does, read as the encoding `chosen` when there is one.
    pub fn open_as(
        &self,
        path: &VfsPath,
        chosen: Option<String>,
        fallback_encoding: &str,
    ) -> Result<DocumentSnapshot> {
        {
            let mut state = self.lock();
            if let Some(id) = state.by_path.get(path).copied()
                && let Some(document) = state.documents.get_mut(&id)
            {
                document.open_count += 1;
                return Ok(document.snapshot(id));
            }
        }
        let bytes = self.vfs.read(path)?;
        let decoded = decoded(&bytes, chosen.as_deref(), fallback_encoding);
        let mut state = self.lock();
        // Another caller may have opened it while the file was being read.
        if let Some(id) = state.by_path.get(path).copied()
            && let Some(document) = state.documents.get_mut(&id)
        {
            document.open_count += 1;
            return Ok(document.snapshot(id));
        }
        state.next_id += 1;
        let id = DocumentId(state.next_id);
        let document = Document {
            path: path.clone(),
            saved_text: TextBuffer::new(&decoded.text),
            text: TextBuffer::new(&decoded.text),
            version: 0,
            saved_version: 0,
            format: decoded.format,
            lossy: decoded.lossy,
            open_count: 1,
            encoding: chosen,
        };
        let snapshot = document.snapshot(id);
        state.documents.insert(id, document);
        state.by_path.insert(path.clone(), id);
        Ok(snapshot)
    }

    pub fn snapshot(&self, id: DocumentId) -> Option<DocumentSnapshot> {
        self.lock()
            .documents
            .get(&id)
            .map(|document| document.snapshot(id))
    }

    pub fn find(&self, path: &VfsPath) -> Option<DocumentId> {
        self.lock().by_path.get(path).copied()
    }

    /// Applies `edits` (ranges relative to `expected_version`, or to the current text when
    /// `None`). Fails with `document.version-conflict` when the document moved on; the caller
    /// rebases and retries. Returns the new version.
    pub fn edit(
        &self,
        id: DocumentId,
        expected_version: Option<u64>,
        edits: Vec<TextEdit>,
        origin: EditOrigin,
        merge_key: Option<&str>,
    ) -> Result<u64> {
        let (version, inverse) = self.apply(id, expected_version, &edits, origin)?;
        let action = Arc::new(EditAction {
            manager: self.me.clone(),
            id,
            forward: edits,
            inverse,
        });
        self.undo.record(&id.to_string(), merge_key, action);
        Ok(version)
    }

    /// Applies edits without recording undo; returns the new version and the inverse edits.
    fn apply(
        &self,
        id: DocumentId,
        expected_version: Option<u64>,
        edits: &[TextEdit],
        origin: EditOrigin,
    ) -> Result<(u64, Vec<TextEdit>)> {
        let change = {
            let mut state = self.lock();
            let document = state.documents.get_mut(&id).ok_or_else(|| unknown(id))?;
            if let Some(expected) = expected_version
                && expected != document.version
            {
                return Err(Error::new("document.version-conflict")
                    .with("document", id.to_string())
                    .with("expected", expected)
                    .with("current", document.version));
            }
            let inverse = inverse_edits(&document.text, edits)?;
            document.text.apply_all(edits)?;
            document.version += 1;
            (
                DocumentChange {
                    id,
                    version: document.version,
                    edits: edits.to_vec(),
                    origin,
                },
                inverse,
            )
        };
        let (change, inverse) = change;
        let version = change.version;
        let _ = self.bus.publish(&DOCUMENT_CHANGED, &change);
        Ok((version, inverse))
    }

    pub fn undo(&self, id: DocumentId) -> Result<()> {
        self.undo.undo(&id.to_string())
    }

    pub fn redo(&self, id: DocumentId) -> Result<()> {
        self.undo.redo(&id.to_string())
    }

    pub fn undo_manager(&self) -> &UndoManager {
        &self.undo
    }

    /// Writes the document in its original format and marks it clean.
    pub fn save(&self, id: DocumentId) -> Result<()> {
        let (path, text, format, version) = {
            let state = self.lock();
            let document = state.documents.get(&id).ok_or_else(|| unknown(id))?;
            (
                document.path.clone(),
                document.text.clone(),
                document.format.clone(),
                document.version,
            )
        };
        self.vfs.save_text(&path, &text.to_string(), &format)?;
        if let Some(document) = self.lock().documents.get_mut(&id) {
            document.saved_version = version;
            document.saved_text = text;
            document.lossy = false;
        }
        Ok(())
    }

    /// Replaces the text with the file's current content (after an external change). A dirty
    /// document is only reloaded with `force`; undo history is cleared either way.
    pub fn reload(&self, id: DocumentId, force: bool, fallback_encoding: &str) -> Result<u64> {
        let (path, chosen) = {
            let state = self.lock();
            let document = state.documents.get(&id).ok_or_else(|| unknown(id))?;
            if document.version != document.saved_version && !force {
                return Err(Error::new("document.dirty").with("document", id.to_string()));
            }
            (document.path.clone(), document.encoding.clone())
        };
        let decoded = decoded(&self.vfs.read(&path)?, chosen.as_deref(), fallback_encoding);
        let current = self.snapshot(id).ok_or_else(|| unknown(id))?;
        let edit = TextEdit::replace(TextRange::up_to(current.text.len()), decoded.text);
        let (version, _) = self.apply(id, None, &[edit], EditOrigin::Reload)?;
        if let Some(document) = self.lock().documents.get_mut(&id) {
            document.saved_version = version;
            document.saved_text = document.text.clone();
            document.format = decoded.format;
            document.lossy = decoded.lossy;
        }
        self.undo.clear(&id.to_string());
        Ok(version)
    }

    /// Whether the file on disk still has the text it was last read or written with here, so
    /// that saving takes nothing away that something else wrote. Fails when it cannot be read.
    pub fn untouched_on_disk(&self, id: DocumentId, fallback_encoding: &str) -> Result<bool> {
        let on_disk = self.on_disk(id, fallback_encoding)?;
        let state = self.lock();
        let document = state.documents.get(&id).ok_or_else(|| unknown(id))?;
        Ok(document.saved_text.to_string() == on_disk.text)
    }

    /// The text and format of the file on disk, read as [`reload`](Self::reload) would.
    pub fn on_disk(&self, id: DocumentId, fallback_encoding: &str) -> Result<DecodedText> {
        let (path, chosen) = {
            let state = self.lock();
            let document = state.documents.get(&id).ok_or_else(|| unknown(id))?;
            (document.path.clone(), document.encoding.clone())
        };
        let bytes = self.vfs.read(&path)?;
        Ok(decoded(&bytes, chosen.as_deref(), fallback_encoding))
    }

    /// Reads the file again as `encoding`, which later reloads keep to. Refused with
    /// `document.dirty` while there are unsaved changes.
    pub fn reopen_as(&self, id: DocumentId, encoding: &str) -> Result<u64> {
        let path = {
            let state = self.lock();
            let document = state.documents.get(&id).ok_or_else(|| unknown(id))?;
            document.path.clone()
        };
        // An unknown encoding fails here, before anything changes.
        decode_text_as(&self.vfs.read(&path)?, encoding)?;
        let before = {
            let mut state = self.lock();
            let document = state.documents.get_mut(&id).ok_or_else(|| unknown(id))?;
            if document.version != document.saved_version {
                return Err(Error::new("document.dirty").with("document", id.to_string()));
            }
            document.encoding.replace(encoding.to_string())
        };
        self.reload(id, false, encoding).inspect_err(|_| {
            if let Some(document) = self.lock().documents.get_mut(&id) {
                document.encoding = before;
            }
        })
    }

    /// Has the document saved as `format` from now on; `vfs.encoding.unmappable` when that
    /// cannot hold its text. Nothing is written yet. Returns the format it had.
    pub fn set_format(&self, id: DocumentId, format: TextFormat) -> Result<TextFormat> {
        let mut state = self.lock();
        let document = state.documents.get_mut(&id).ok_or_else(|| unknown(id))?;
        encode_text(&document.text.to_string(), &format)?;
        // Read again it is read as what it is stored as now, unless its bytes tell that.
        document.encoding = (!told_by_bytes(&format)).then(|| format.encoding.clone());
        Ok(std::mem::replace(&mut document.format, format))
    }

    /// Releases one open; the document is dropped when the last one closes. Unsaved changes
    /// are discarded, so callers ask the user first.
    pub fn close(&self, id: DocumentId) -> Result<bool> {
        let mut state = self.lock();
        let document = state.documents.get_mut(&id).ok_or_else(|| unknown(id))?;
        document.open_count -= 1;
        if document.open_count > 0 {
            return Ok(false);
        }
        if let Some(document) = state.documents.remove(&id) {
            state.by_path.remove(&document.path);
        }
        drop(state);
        self.undo.clear(&id.to_string());
        Ok(true)
    }

    /// Gives document `id` the file at `path`, whose file was moved there: same text, version
    /// and history. Refused when another document holds `path`.
    pub fn relocate(&self, id: DocumentId, path: &VfsPath) -> Result<()> {
        let mut state = self.lock();
        if state.by_path.get(path).is_some_and(|other| *other != id) {
            return Err(Error::new("document.exists").with("path", path.to_string()));
        }
        let document = state.documents.get_mut(&id).ok_or_else(|| unknown(id))?;
        let old = std::mem::replace(&mut document.path, path.clone());
        state.by_path.remove(&old);
        state.by_path.insert(path.clone(), id);
        Ok(())
    }

    pub fn dirty_documents(&self) -> Vec<DocumentId> {
        let mut ids: Vec<_> = self
            .lock()
            .documents
            .iter()
            .filter(|(_, document)| document.version != document.saved_version)
            .map(|(id, _)| *id)
            .collect();
        ids.sort();
        ids
    }
}

/// Edits that turn the text after applying `edits` back into `text`.
fn inverse_edits(text: &TextBuffer, edits: &[TextEdit]) -> Result<Vec<TextEdit>> {
    let mut ordered: Vec<&TextEdit> = edits.iter().collect();
    ordered.sort_by_key(|edit| (edit.range.start(), edit.range.end()));
    let mut shift: i64 = 0;
    let mut inverse = Vec::with_capacity(edits.len());
    for edit in ordered {
        let removed = text.slice(edit.range)?;
        let start = i64::from(edit.range.start().raw()) + shift;
        let inserted = i64::try_from(edit.insert.len()).unwrap_or(i64::MAX);
        let start = u32::try_from(start).map_err(|_| Error::new("text.range.out-of-bounds"))?;
        let len = u32::try_from(inserted).map_err(|_| Error::new("text.range.out-of-bounds"))?;
        inverse.push(TextEdit::replace(
            TextRange::at(TextSize::new(start), TextSize::new(len)),
            removed,
        ));
        shift += inserted - i64::from(edit.range.len().raw());
    }
    Ok(inverse)
}

struct EditAction {
    manager: Weak<DocumentManager>,
    id: DocumentId,
    forward: Vec<TextEdit>,
    inverse: Vec<TextEdit>,
}

impl EditAction {
    fn run(&self, edits: &[TextEdit], origin: EditOrigin) -> Result<()> {
        let manager = self.manager.upgrade().ok_or_else(|| unknown(self.id))?;
        manager.apply(self.id, None, edits, origin).map(|_| ())
    }
}

impl UndoableAction for EditAction {
    fn undo(&self) -> Result<()> {
        self.run(&self.inverse, EditOrigin::Undo)
    }

    fn redo(&self) -> Result<()> {
        self.run(&self.forward, EditOrigin::Redo)
    }
}

#[cfg(test)]
#[path = "documents_test.rs"]
mod tests;
