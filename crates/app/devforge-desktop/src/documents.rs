//! Open documents over the protocol.
//!
//! The core holds the authoritative text; each window's editors keep a copy and send their
//! edits with the version they were made against. Positions on the protocol are UTF-16 offsets,
//! which is how editors in the page count. Every accepted change, whoever made it (a window,
//! undo, a plugin, a reload), reaches every session as `document/changed` with the version it
//! produced and the window it came from, so a window recognises its own edits and maps others
//! onto the changes it has not sent yet.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use devforge_base::{Error, Result};
use devforge_core::{
    DOCUMENT_CHANGED, DocumentChange, DocumentId, DocumentManager, DocumentSnapshot, EditOrigin,
};
use devforge_ext::{MessageBus, Scope};
use devforge_protocol::{Endpoint, Router};
use devforge_text::{TextBuffer, TextEdit, TextRange, TextSize};
use devforge_vfs::{
    ArchiveFileSystem, FileSystemProvider, Scheme, TextFormat, Vfs, VfsChangeSet, VfsPath,
    decode_text, encode_text, told_by_bytes,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::binary_files::BinaryFiles;
use crate::file_formats::{ChosenEncodings, Conversion, FORMAT};
use crate::file_styles::FileStyles;
use crate::file_systems::View;
use crate::file_types::{FileTypes, Opening};
use crate::sessions::{Listeners, from_value, lock, to_value};
use crate::text_diff::text_edits;

/// Sent to every session for every accepted change.
pub const CHANGED: &str = "document/changed";
/// Sent to every session when a document was written to disk.
pub const SAVED: &str = "document/saved";
/// An open document whose file moved: `{id, path, name}`.
pub const MOVED: &str = "document/moved";
/// Tells windows the file of a document was deleted.
pub const DELETED: &str = "document/deleted";

/// How files that are not UTF-8 are read: as what their bytes look like.
const FALLBACK_ENCODING: &str = devforge_vfs::GUESS;

/// One replacement, in UTF-16 offsets of the text before the change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub from: usize,
    pub to: usize,
    pub insert: String,
}

/// What `document/open` and `document/get` answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentInfo {
    pub id: DocumentId,
    pub path: String,
    pub name: String,
    pub version: u64,
    pub text: String,
    pub dirty: bool,
    /// Some bytes could not be decoded; saving would replace them.
    pub lossy: bool,
    /// How the file is stored.
    pub format: TextFormat,
    /// A file of a plugin's file system (see [`crate::file_systems`]): it cannot be changed.
    pub readonly: bool,
    /// The ways to show the file, when it is one of several views of the same file.
    pub views: Vec<View>,
}

/// What `document/changed` carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedParams {
    pub id: DocumentId,
    /// The version the change produced; it applies to `version - 1`.
    pub version: u64,
    pub changes: Vec<Change>,
    pub origin: EditOrigin,
    /// The editor (or window) whose edit this was; `None` for the core's own changes.
    pub source: Option<String>,
    pub dirty: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenParams {
    path: String,
    /// Opens it even if it is not text.
    #[serde(default)]
    as_text: bool,
    /// Fails when the user has yet to say how to open files of its kind (`file_types.rs`).
    #[serde(default)]
    ask: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdParams {
    id: DocumentId,
}

#[derive(Debug, Deserialize)]
struct UnaskedParams {
    /// All of the window's documents when missing.
    #[serde(default)]
    ids: Option<Vec<DocumentId>>,
    /// Whether the user is still at it.
    #[serde(default)]
    typing: bool,
    /// What documents were at when the user left them; one typed in since is left alone.
    #[serde(default)]
    versions: Vec<(DocumentId, u64)>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EditParams {
    id: DocumentId,
    version: u64,
    changes: Vec<Change>,
    /// Consecutive edits with the same group undo together (e.g. `input`).
    #[serde(default)]
    group: Option<String>,
    /// Names the editor that made the edit, so it recognises its own change when it comes
    /// back; the window's label if missing.
    #[serde(default)]
    source: Option<String>,
}

#[derive(Debug, Default)]
struct Shadows {
    /// The text of each open document as the sessions last heard of it.
    texts: HashMap<DocumentId, TextBuffer>,
    /// The editor whose edit is being applied.
    source: Option<String>,
    /// Documents each window opened, to release them when it closes.
    opened: HashMap<String, Vec<DocumentId>>,
    /// Those being opened, whose unsaved changes may not have been put back yet.
    opening: Vec<DocumentId>,
}

/// How files are to be written as they are saved.
#[derive(Debug, Default)]
struct Styles {
    of: std::sync::OnceLock<Arc<FileStyles>>,
    /// The documents saved as they were typed, whose style is still to be applied.
    due: Mutex<HashSet<DocumentId>>,
}

#[derive(Debug)]
pub struct Documents {
    manager: Arc<DocumentManager>,
    vfs: Arc<Vfs>,
    bytes: Arc<BinaryFiles>,
    redirect: RedirectSlot,
    opened: OpenedHooks,
    changed: Arc<ChangedHooks>,
    shadows: Arc<Mutex<Shadows>>,
    /// One edit at a time, so an edit's offsets are converted against the text it applies to.
    editing: Mutex<()>,
    listeners: Arc<Listeners>,
    closed: ClosedHooks,
    saved: SavedHooks,
    files: FileHooks,
    recovery: Recovery,
    encodings: std::sync::OnceLock<ChosenEncodings>,
    styles: Styles,
    _scope: Arc<Scope>,
}

/// An open document, for whoever keeps its unsaved changes (see `hot_exit.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenDocument {
    pub id: DocumentId,
    pub path: String,
    pub version: u64,
    pub dirty: bool,
    /// Whether it is still being opened: that it has no unsaved changes means nothing yet.
    pub opening: bool,
    /// The windows that have it open.
    pub windows: Vec<String>,
}

type Restorer = Box<dyn Fn(&str, &str) -> Option<String> + Send + Sync>;
type Discarded = Box<dyn Fn(&str, &str) + Send + Sync>;

/// Where unsaved changes kept from an earlier run come from, and who hears that a document
/// was closed without saving.
#[derive(Default)]
struct Recovery {
    restorer: std::sync::OnceLock<Restorer>,
    discarded: std::sync::OnceLock<Discarded>,
    /// Documents whose text is from an earlier run and was not saved since: their file may have
    /// changed in between.
    restored: Mutex<std::collections::HashSet<DocumentId>>,
}

impl std::fmt::Debug for Recovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Recovery")
    }
}

/// Called with every document that closed for good.
#[derive(Default)]
struct ClosedHooks(Mutex<Vec<ClosedHook>>);

#[derive(Default)]
struct SavedHooks(Mutex<Vec<SavedHook>>);

type SavedHook = Box<dyn Fn(&Path) + Send + Sync>;

impl std::fmt::Debug for SavedHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} hooks", lock(&self.0).len())
    }
}

type MovedHook = Box<dyn Fn(&Path, &Path) + Send + Sync>;

type DeletingHook = Box<dyn Fn(&[PathBuf]) + Send + Sync>;

/// Called for files and folders of the disk, open or not.
#[derive(Default)]
struct FileHooks {
    moved: Mutex<Vec<MovedHook>>,
    deleting: Mutex<Vec<DeletingHook>>,
}

impl std::fmt::Debug for FileHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileHooks").finish_non_exhaustive()
    }
}

type ClosedHook = Box<dyn Fn(DocumentId) + Send + Sync>;

type OpenedHook = Box<dyn Fn(&str, &DocumentSnapshot) + Send + Sync>;

/// Called with every open of a document by a window.
#[derive(Default)]
struct OpenedHooks(Mutex<Vec<OpenedHook>>);

impl std::fmt::Debug for OpenedHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} hooks", lock(&self.0).len())
    }
}

type ChangedHook = Box<dyn Fn(&ChangedParams) + Send + Sync>;

/// Called with every change of an open document, in order, before the sessions hear of it.
#[derive(Default)]
struct ChangedHooks(Mutex<Vec<ChangedHook>>);

impl std::fmt::Debug for ChangedHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} hooks", lock(&self.0).len())
    }
}

impl std::fmt::Debug for ClosedHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} hooks", lock(&self.0).len())
    }
}

/// Converts byte edits on `before` to UTF-16 changes.
fn to_changes(before: &TextBuffer, edits: &[TextEdit]) -> Result<Vec<Change>> {
    let mut changes = edits
        .iter()
        .map(|edit| {
            Ok(Change {
                from: before.utf16_of_offset(edit.range.start())?,
                to: before.utf16_of_offset(edit.range.end())?,
                insert: edit.insert.clone(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    changes.sort_by_key(|change| (change.from, change.to));
    Ok(changes)
}

/// Converts UTF-16 changes on `text` to byte edits.
fn to_edits(text: &TextBuffer, changes: &[Change]) -> Result<Vec<TextEdit>> {
    changes
        .iter()
        .map(|change| {
            if change.from > change.to {
                return Err(Error::new("document.change.invalid")
                    .with("from", change.from)
                    .with("to", change.to));
            }
            let range = TextRange::new(
                text.offset_of_utf16(change.from)?,
                text.offset_of_utf16(change.to)?,
            );
            Ok(TextEdit::replace(range, change.insert.clone()))
        })
        .collect()
}

/// Fails with `document.read-only` for a document of a file that cannot be changed.
fn refuse_read_only(snapshot: &DocumentSnapshot) -> Result<()> {
    if read_only(&snapshot.path) {
        return Err(Error::new("document.read-only").with("path", snapshot.path.to_string()));
    }
    Ok(())
}

fn info(snapshot: &DocumentSnapshot) -> DocumentInfo {
    let local = snapshot.path.to_local();
    DocumentInfo {
        id: snapshot.id,
        path: local
            .as_ref()
            .map_or_else(|| snapshot.path.to_string(), |p| p.display().to_string()),
        name: snapshot
            .path
            .file_name()
            .map_or_else(|| snapshot.path.to_string(), ToString::to_string),
        version: snapshot.version,
        text: snapshot.text.to_string(),
        dirty: snapshot.dirty,
        lossy: snapshot.lossy,
        format: snapshot.format.clone(),
        readonly: read_only(&snapshot.path),
        views: Vec::new(),
    }
}

/// Whether the file at `path` cannot be changed: one not on disk nor untitled.
pub fn read_only(path: &VfsPath) -> bool {
    !matches!(path.scheme().as_str(), Scheme::FILE | Scheme::UNTITLED)
}

/// What a file opened by the path the page gives opens as: the text form of a path
/// (`jar:///a.jar!/A.class`), or a local path.
pub fn requested_path(text: &str) -> Result<VfsPath> {
    match text.split_once("://") {
        Some((scheme, _)) if Scheme::parse(scheme).is_ok() => VfsPath::parse(text),
        _ => VfsPath::from_local(Path::new(text)),
    }
}

/// What a file opens as instead, if anything (see [`Documents::set_redirect`]).
type Redirect = Arc<dyn Fn(&VfsPath) -> Option<VfsPath> + Send + Sync>;
/// The ways to show a file (see [`Documents::set_views`]).
type Views = Arc<dyn Fn(&VfsPath) -> Vec<View> + Send + Sync>;

#[derive(Default)]
struct RedirectSlot(
    std::sync::OnceLock<Redirect>,
    std::sync::OnceLock<Views>,
    std::sync::OnceLock<Box<NotText>>,
    std::sync::OnceLock<Arc<FileTypes>>,
);

/// Whether the file at a path is known not to be text, whatever its bytes look like.
type NotText = dyn Fn(&Path) -> bool + Send + Sync;

impl std::fmt::Debug for RedirectSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.get().is_some() {
            "RedirectSlot(set)"
        } else {
            "RedirectSlot"
        })
    }
}

impl Documents {
    pub fn new() -> Result<Self> {
        let bus = MessageBus::new("desktop");
        let scope = Scope::root("documents");
        let vfs = Arc::new(Vfs::new());
        let archives = Arc::new(ArchiveFileSystem::jar());
        vfs.register(Arc::clone(&archives) as Arc<dyn FileSystemProvider>);
        let manager = DocumentManager::new(Arc::clone(&vfs), Arc::clone(&bus));
        let shadows: Arc<Mutex<Shadows>> = Arc::default();
        let listeners: Arc<Listeners> = Arc::default();
        let changed: Arc<ChangedHooks> = Arc::default();
        let (sink, notify, weak, hooks) = (
            Arc::clone(&shadows),
            Arc::clone(&listeners),
            Arc::downgrade(&manager),
            Arc::clone(&changed),
        );
        bus.subscribe(&DOCUMENT_CHANGED, &scope, move |change: &DocumentChange| {
            let Some(manager) = weak.upgrade() else {
                return;
            };
            forward(&manager, &sink, &notify, &hooks, change);
        })?;
        Ok(Self {
            manager,
            bytes: Arc::new(BinaryFiles::new(archives)),
            vfs,
            redirect: RedirectSlot::default(),
            opened: OpenedHooks::default(),
            changed,
            shadows,
            editing: Mutex::new(()),
            listeners,
            closed: ClosedHooks::default(),
            saved: SavedHooks::default(),
            files: FileHooks::default(),
            recovery: Recovery::default(),
            encodings: std::sync::OnceLock::new(),
            styles: Styles::default(),
            _scope: scope,
        })
    }

    pub fn manager(&self) -> &Arc<DocumentManager> {
        &self.manager
    }

    /// The bytes of files that are not text.
    pub fn bytes(&self) -> &Arc<BinaryFiles> {
        &self.bytes
    }

    /// The VFS documents are read from, where plugins' file systems are served.
    pub fn vfs(&self) -> &Arc<Vfs> {
        &self.vfs
    }

    /// Has a file open as the one `redirect` names instead, when it names one (a class file
    /// as its decompiled source, say).
    pub fn set_redirect(
        &self,
        redirect: impl Fn(&VfsPath) -> Option<VfsPath> + Send + Sync + 'static,
    ) {
        let _ = self.redirect.0.set(Arc::new(redirect));
    }

    /// Has a document list the ways `views` gives to show its file.
    pub fn set_views(&self, views: impl Fn(&VfsPath) -> Vec<View> + Send + Sync + 'static) {
        let _ = self.redirect.1.set(Arc::new(views));
    }

    /// Has the files `known` takes shown by their bytes, also when these look like text.
    pub fn set_not_text(&self, known: impl Fn(&Path) -> bool + Send + Sync + 'static) {
        let _ = self.redirect.2.set(Box::new(known));
    }

    /// Has files opened the way the user chose for their kind.
    pub fn set_file_types(&self, types: Arc<FileTypes>) {
        let _ = self.redirect.3.set(types);
    }

    /// Fails when the file the page names is to be asked about, or opened elsewhere.
    fn ask_kind(&self, text: &str) -> Result<()> {
        let path = requested_path(text)?;
        let elsewhere = self.redirect.0.get().and_then(|redirect| redirect(&path));
        match (self.redirect.3.get(), path.to_local()) {
            (Some(types), Some(local)) if elsewhere.is_none() => types.ask(&local),
            _ => Ok(()),
        }
    }

    /// What the page is told of a document: [`info`] with the ways to show its file.
    fn described(&self, snapshot: &DocumentSnapshot) -> DocumentInfo {
        let mut document = info(snapshot);
        if let Some(views) = self.redirect.1.get() {
            document.views = views(&snapshot.path);
        }
        document
    }

    /// Fails with `document.binary` when the file the page names is not text and does not open
    /// as something that is.
    fn refuse_binary(&self, text: &str) -> Result<()> {
        let path = requested_path(text)?;
        let elsewhere = self.redirect.0.get().and_then(|redirect| redirect(&path));
        match path.to_local() {
            Some(local) if elsewhere.is_none() => {
                let chosen = self.redirect.3.get().and_then(|types| types.chosen(&local));
                let known = match chosen {
                    Some(Opening::Text) => return Ok(()),
                    Some(Opening::Bytes) => true,
                    _ => self.redirect.2.get().is_some_and(|known| known(&local)),
                };
                crate::binary_files::refuse(&local, known)
            }
            None if elsewhere.is_none() && path.scheme().as_str() == Scheme::JAR => {
                let name = Path::new(path.path());
                let known = self.redirect.2.get().is_some_and(|known| known(name));
                self.bytes.refuse(&path, known)
            }
            _ => Ok(()),
        }
    }

    /// Opens the file the page names (see [`requested_path`]) for `window`.
    pub fn open_requested(&self, window: &str, text: &str) -> Result<DocumentInfo> {
        self.open_path(window, requested_path(text)?)
    }

    /// Opens the file at `path` for `window`. A document opened for the first time takes the
    /// unsaved changes kept for it, if any (see [`Documents::set_restorer`]).
    pub fn open(&self, window: &str, path: &Path) -> Result<DocumentInfo> {
        self.open_path(window, VfsPath::from_local(path)?)
    }

    /// Opens the file at `path` (or the one it opens as) for `window`.
    pub fn open_path(&self, window: &str, path: VfsPath) -> Result<DocumentInfo> {
        let path = self
            .redirect
            .0
            .get()
            .and_then(|redirect| redirect(&path))
            .unwrap_or(path);
        let chosen = self.encodings.get().and_then(|kept| kept.get(&path));
        let snapshot = self.manager.open_as(&path, chosen, FALLBACK_ENCODING)?;
        let first = {
            let mut shadows = lock(&self.shadows);
            // One only borrowed (see `borrow_file`) has not taken its unsaved changes yet.
            let first = !shadows
                .opened
                .values()
                .any(|open| open.contains(&snapshot.id));
            shadows
                .texts
                .entry(snapshot.id)
                .or_insert_with(|| snapshot.text.clone());
            shadows
                .opened
                .entry(window.to_string())
                .or_default()
                .push(snapshot.id);
            shadows.opening.push(snapshot.id);
            first
        };
        let opened = self.opened_first(window, &snapshot, first);
        let mut shadows = lock(&self.shadows);
        let at = shadows.opening.iter().position(|id| *id == snapshot.id);
        if let Some(at) = at {
            shadows.opening.swap_remove(at);
        }
        opened
    }

    /// Tells of `snapshot`, just opened, and puts back what is kept for it if it is the `first`.
    fn opened_first(
        &self,
        window: &str,
        snapshot: &DocumentSnapshot,
        first: bool,
    ) -> Result<DocumentInfo> {
        for hook in lock(&self.opened.0).iter() {
            hook(window, snapshot);
        }
        let document = self.described(snapshot);
        if first
            && !snapshot.dirty
            && let Some(restorer) = self.recovery.restorer.get()
            && let Some(text) = restorer(window, &document.path)
            && text != document.text
        {
            let _editing = lock(&self.editing);
            let whole = TextRange::up_to(snapshot.text.len());
            self.manager.edit(
                snapshot.id,
                Some(snapshot.version),
                vec![TextEdit::replace(whole, text)],
                EditOrigin::Reload,
                None,
            )?;
            lock(&self.recovery.restored).insert(snapshot.id);
            return self.get(snapshot.id);
        }
        Ok(document)
    }

    /// Has `restorer(window, path)` give the unsaved text to open a document with.
    pub fn set_restorer(
        &self,
        restorer: impl Fn(&str, &str) -> Option<String> + Send + Sync + 'static,
    ) {
        let _ = self.recovery.restorer.set(Box::new(restorer));
    }

    /// Calls `hook(window, path)` when `window` closes a document for good without saving
    /// it; a window closing is not that.
    pub fn on_discarded(&self, hook: impl Fn(&str, &str) + Send + Sync + 'static) {
        let _ = self.recovery.discarded.set(Box::new(hook));
    }

    /// Every open document.
    pub fn open_documents(&self) -> Vec<OpenDocument> {
        let (opened, opening) = {
            let shadows = lock(&self.shadows);
            let opened: Vec<(String, Vec<DocumentId>)> = shadows
                .opened
                .iter()
                .map(|(window, ids)| (window.clone(), ids.clone()))
                .collect();
            (opened, shadows.opening.clone())
        };
        let mut documents: Vec<OpenDocument> = Vec::new();
        for (window, ids) in opened {
            for id in ids {
                if let Some(document) = documents.iter_mut().find(|d| d.id == id) {
                    if !document.windows.contains(&window) {
                        document.windows.push(window.clone());
                    }
                    continue;
                }
                let Some(snapshot) = self.manager.snapshot(id) else {
                    continue;
                };
                let path = info(&snapshot).path;
                documents.push(OpenDocument {
                    id,
                    path,
                    version: snapshot.version,
                    dirty: snapshot.dirty,
                    opening: opening.contains(&id),
                    windows: vec![window.clone()],
                });
            }
        }
        documents.sort_by_key(|document| document.id);
        documents
    }

    /// Reloads the open documents of `changes`' files whose text on disk is no longer theirs;
    /// documents with unsaved changes are left alone.
    pub fn files_changed(&self, changes: &VfsChangeSet) {
        for path in changes.modified.iter().chain(&changes.created) {
            let Some(id) = self.manager.find(path) else {
                continue;
            };
            let Some(snapshot) = self.manager.snapshot(id) else {
                continue;
            };
            if snapshot.dirty {
                continue;
            }
            let Ok(on_disk) = self.manager.on_disk(id, FALLBACK_ENCODING) else {
                continue;
            };
            if on_disk.text == snapshot.text.to_string() && on_disk.format == snapshot.format {
                continue;
            }
            if let Err(error) = self.manager.reload(id, false, FALLBACK_ENCODING) {
                tracing::debug!(code = error.code(), %path, "an open file was not reloaded");
            } else if on_disk.format != snapshot.format {
                self.tell_format(id);
            }
        }
    }

    /// The core wrote the file at `path`: an open document of it follows at once, before the
    /// disk is heard of.
    pub fn written(&self, path: &Path) {
        if let Ok(path) = VfsPath::from_local(path) {
            self.files_changed(&VfsChangeSet {
                modified: vec![path],
                ..VfsChangeSet::default()
            });
        }
    }

    /// The open document of the file at `path`: its id, version and whether it has unsaved
    /// changes; `None` when the file is not open.
    pub fn open_state(&self, path: &Path) -> Option<(DocumentId, u64, bool)> {
        let path = VfsPath::from_local(path).ok()?;
        let id = self.manager.find(&path)?;
        self.manager
            .snapshot(id)
            .map(|snapshot| (id, snapshot.version, snapshot.dirty))
    }

    /// Reads the file at `path` from disk as an editor would: its encoding detected, bytes it
    /// cannot decode replaced. `None` when it cannot be read.
    pub fn disk_text(&self, path: &Path) -> Option<String> {
        let path = VfsPath::from_local(path).ok()?;
        let bytes = self.vfs().read(&path).ok()?;
        Some(decode_text(&bytes, FALLBACK_ENCODING).text)
    }

    /// The bytes that give the file at `path` the text `text` as it is stored now: its encoding,
    /// byte order mark and line ends. `document.not-text` when some of its bytes cannot be
    /// decoded, which would be lost.
    pub fn stored_bytes(&self, path: &Path, text: &str) -> Result<Vec<u8>> {
        let known = VfsPath::from_local(path)?;
        let Ok(bytes) = self.vfs().read(&known) else {
            return Ok(text.as_bytes().to_vec());
        };
        let now = decode_text(&bytes, FALLBACK_ENCODING);
        if now.lossy {
            return Err(Error::new("document.not-text").with("path", path.display().to_string()));
        }
        encode_text(text, &now.format)
    }

    /// The text of the open document of the file at `path`, if it is open.
    pub fn text_of(&self, path: &Path) -> Option<String> {
        let path = VfsPath::from_local(path).ok()?;
        let id = self.manager.find(&path)?;
        self.manager
            .snapshot(id)
            .map(|snapshot| snapshot.text.to_string())
    }

    /// The text of the file at `path`, as it is edited or on disk, without opening it;
    /// `document.not-text` when there is none to show.
    pub fn readable(&self, path: &Path) -> Result<String> {
        self.text_of(path)
            .or_else(|| crate::find_in_files::read_text(path))
            .ok_or_else(|| Error::new("document.not-text").with("path", path.display().to_string()))
    }

    pub fn get(&self, id: DocumentId) -> Result<DocumentInfo> {
        self.manager
            .snapshot(id)
            .map(|snapshot| self.described(&snapshot))
            .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))
    }

    /// Applies `changes` made by `source` (an editor or a window) against `version`; returns
    /// the new version.
    pub fn edit(
        &self,
        source: &str,
        id: DocumentId,
        version: u64,
        changes: &[Change],
        group: Option<&str>,
    ) -> Result<u64> {
        let _editing = lock(&self.editing);
        let snapshot = self
            .manager
            .snapshot(id)
            .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
        refuse_read_only(&snapshot)?;
        if snapshot.version != version {
            return Err(Error::new("document.version-conflict")
                .with("document", id.to_string())
                .with("expected", version)
                .with("current", snapshot.version));
        }
        let edits = to_edits(&snapshot.text, changes)?;
        lock(&self.shadows).source = Some(source.to_string());
        let result = self
            .manager
            .edit(id, Some(version), edits, EditOrigin::User, group);
        lock(&self.shadows).source = None;
        result
    }

    /// Replaces the text of document `id`, at `version`, with `text`: one change a plugin made,
    /// undone as one, which every editor takes as a change from elsewhere. Only what differs
    /// is replaced, each run of whitespace on its own when only whitespace differs, so cursors
    /// stay where they were. Returns the new version, or `None` when the text is already
    /// `text`.
    pub fn replace_text(&self, id: DocumentId, version: u64, text: &str) -> Result<Option<u64>> {
        let _editing = lock(&self.editing);
        let snapshot = self
            .manager
            .snapshot(id)
            .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
        refuse_read_only(&snapshot)?;
        if snapshot.version != version {
            return Err(Error::new("document.version-conflict")
                .with("document", id.to_string())
                .with("expected", version)
                .with("current", snapshot.version));
        }
        self.replace(&snapshot, text_edits(&snapshot.text.to_string(), text))
    }

    /// Makes `edits`, byte ranges with what replaces them, of what `snapshot` shows, as
    /// [`Self::replace_text`] does. The caller holds the lock of edits.
    fn replace(
        &self,
        snapshot: &DocumentSnapshot,
        edits: Vec<(std::ops::Range<usize>, String)>,
    ) -> Result<Option<u64>> {
        let edits: Vec<TextEdit> = edits
            .into_iter()
            .map(|(range, insert)| {
                let size = |offset: usize| TextSize::new(u32::try_from(offset).unwrap_or(u32::MAX));
                TextEdit::replace(TextRange::new(size(range.start), size(range.end)), insert)
            })
            .collect();
        if edits.is_empty() {
            return Ok(None);
        }
        let group = format!("replace:{}", snapshot.version);
        self.manager
            .edit(
                snapshot.id,
                Some(snapshot.version),
                edits,
                EditOrigin::Plugin,
                Some(&group),
            )
            .map(Some)
    }

    /// Undoes the last change; with nothing left to undo it does nothing, as the key press
    /// past the start of the history is not a mistake worth reporting.
    pub fn undo(&self, id: DocumentId) -> Result<()> {
        let _editing = lock(&self.editing);
        if !self.manager.undo_manager().can_undo(&id.to_string()) {
            return Ok(());
        }
        self.manager.undo(id)
    }

    /// Redoes the last undone change; with nothing left to redo it does nothing.
    pub fn redo(&self, id: DocumentId) -> Result<()> {
        let _editing = lock(&self.editing);
        if !self.manager.undo_manager().can_redo(&id.to_string()) {
            return Ok(());
        }
        self.manager.redo(id)
    }

    /// Remembers the encodings users choose in `chosen`.
    pub fn set_encodings(&self, chosen: ChosenEncodings) {
        let _ = self.encodings.set(chosen);
    }

    /// Saves files as `styles` says from now on.
    pub fn set_styles(&self, styles: Arc<FileStyles>) {
        let _ = self.styles.of.set(styles);
    }

    /// Gives document `id` the text and format its file is to have, if it has unsaved changes
    /// or was saved without. What cannot be done is left: the document is saved all the same.
    /// With `only`, a text of another version is left to a later time.
    fn apply_style(&self, id: DocumentId, only: Option<u64>) {
        let due = lock(&self.styles.due).remove(&id);
        let (Some(styles), Some(snapshot)) = (self.styles.of.get(), self.manager.snapshot(id))
        else {
            return;
        };
        if !(snapshot.dirty || due) || snapshot.lossy {
            return;
        }
        let Some(path) = snapshot.path.to_local() else {
            return;
        };
        let style = styles.of(&path);
        // The plugin may have taken a while: what was typed meanwhile is of the text, too.
        let _editing = lock(&self.editing);
        let Some(snapshot) = self.manager.snapshot(id) else {
            return;
        };
        if only.is_some_and(|version| version != snapshot.version) {
            lock(&self.styles.due).insert(id);
            return;
        }
        let edits = style.edits(&snapshot.text.to_string());
        let styled = refuse_read_only(&snapshot).and_then(|()| self.replace(&snapshot, edits));
        if let Err(error) = styled {
            tracing::debug!(code = error.code(), "a document keeps its text");
        }
        let format = style.format(&snapshot.format);
        // Not where the encoding lacks a character of the text.
        if format != snapshot.format
            && encode_text(&snapshot.text.to_string(), &format).is_ok()
            && self.manager.set_format(id, format).is_ok()
        {
            self.tell_format(id);
        }
    }

    fn tell_format(&self, id: DocumentId) {
        if let Some(snapshot) = self.manager.snapshot(id) {
            let told = json!({ "id": id, "format": snapshot.format, "lossy": snapshot.lossy });
            self.listeners.notify(FORMAT, told);
        }
    }

    /// Reads the file of document `id` again as `encoding`, and always from now on.
    pub fn reopen_as(&self, id: DocumentId, encoding: &str) -> Result<()> {
        let _editing = lock(&self.editing);
        self.manager.reopen_as(id, encoding)?;
        self.tell_format(id);
        match (self.encodings.get(), self.manager.snapshot(id)) {
            (Some(kept), Some(snapshot)) => kept.set(&snapshot.path, encoding),
            _ => Ok(()),
        }
    }

    /// Saves document `id` stored as `conversion` says; when that fails it is as before.
    pub fn convert(&self, id: DocumentId, conversion: &Conversion) -> Result<()> {
        let snapshot = self
            .manager
            .snapshot(id)
            .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
        refuse_read_only(&snapshot)?;
        let mut format = snapshot.format;
        if let Some(encoding) = &conversion.encoding {
            format.encoding.clone_from(encoding);
            // UTF-16 is not told from other bytes without its mark.
            format.bom = encoding.to_uppercase().starts_with("UTF-16");
        }
        format.bom = conversion.bom.unwrap_or(format.bom);
        format.line_separator = conversion.line_separator.unwrap_or(format.line_separator);
        let (told, encoding) = (told_by_bytes(&format), format.encoding.clone());
        let before = self.manager.set_format(id, format)?;
        if let Err(error) = self.save_as_it_is(id) {
            let _ = self.manager.set_format(id, before);
            return Err(error);
        }
        self.tell_format(id);
        let Some(kept) = self.encodings.get() else {
            return Ok(());
        };
        if told {
            kept.forget(&snapshot.path)
        } else {
            kept.set(&snapshot.path, &encoding)
        }
    }

    /// Saves document `id`, in the style its file is to have.
    pub fn save(&self, id: DocumentId) -> Result<()> {
        self.apply_style(id, None);
        self.save_as_it_is(id)
    }

    fn save_as_it_is(&self, id: DocumentId) -> Result<()> {
        self.manager.save(id)?;
        lock(&self.recovery.restored).remove(&id);
        let version = self.manager.snapshot(id).map_or(0, |s| s.version);
        self.listeners
            .notify(SAVED, json!({ "id": id, "version": version }));
        if let Some(path) = self.manager.snapshot(id).and_then(|s| s.path.to_local()) {
            for hook in lock(&self.saved.0).iter() {
                hook(&path);
            }
        }
        Ok(())
    }

    /// The file of an open document moved from `from` to `to` (already done on disk): the
    /// document follows it with its text and history. Whoever follows documents hears it
    /// closed and opened again at its new path; the windows hear `document/moved`. Nothing
    /// happens when no document holds `from`.
    pub fn moved(&self, from: &Path, to: &Path) -> Result<()> {
        let (from, to) = (VfsPath::from_local(from)?, VfsPath::from_local(to)?);
        let Some(id) = self.manager.find(&from) else {
            return Ok(());
        };
        if self.manager.find(&to).is_some() {
            return Err(Error::new("document.exists").with("path", to.to_string()));
        }
        for hook in lock(&self.closed.0).iter() {
            hook(id);
        }
        self.manager.relocate(id, &to)?;
        let snapshot = self
            .manager
            .snapshot(id)
            .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
        let windows: Vec<String> = lock(&self.shadows)
            .opened
            .iter()
            .filter(|(_, ids)| ids.contains(&id))
            .map(|(window, _)| window.clone())
            .collect();
        for window in &windows {
            for hook in lock(&self.opened.0).iter() {
                hook(window, &snapshot);
            }
        }
        let shown = info(&snapshot);
        self.listeners.notify(
            MOVED,
            json!({ "id": id, "path": shown.path, "name": shown.name }),
        );
        Ok(())
    }

    /// The file of an open document was deleted (moved to the trash): the windows hear
    /// `document/deleted {id}` and close it.
    pub fn deleted(&self, path: &Path) {
        let Ok(path) = VfsPath::from_local(path) else {
            return;
        };
        if let Some(id) = self.manager.find(&path) {
            self.listeners.notify(DELETED, json!({ "id": id }));
        }
    }

    /// Calls `hook` with the file of every document saved.
    pub fn on_saved(&self, hook: impl Fn(&Path) + Send + Sync + 'static) {
        lock(&self.saved.0).push(Box::new(hook));
    }

    /// Calls `hook` with where each file or folder the IDE moved was and where it is.
    pub fn on_file_moved(&self, hook: impl Fn(&Path, &Path) + Send + Sync + 'static) {
        lock(&self.files.moved).push(Box::new(hook));
    }

    /// The file or folder `from` is at `to` now.
    pub fn file_moved(&self, from: &Path, to: &Path) {
        for hook in lock(&self.files.moved).iter() {
            hook(from, to);
        }
    }

    /// Calls `hook` with files and folders the IDE is about to delete, while they are there.
    pub fn on_files_deleting(&self, hook: impl Fn(&[PathBuf]) + Send + Sync + 'static) {
        lock(&self.files.deleting).push(Box::new(hook));
    }

    /// `paths` are about to be deleted.
    pub fn files_deleting(&self, paths: &[PathBuf]) {
        for hook in lock(&self.files.deleting).iter() {
            hook(paths);
        }
    }

    /// Saves every document with unsaved changes; returns how many were saved.
    pub fn save_all(&self) -> Result<usize> {
        let dirty = self.manager.dirty_documents();
        for id in &dirty {
            self.save(*id)?;
        }
        Ok(dirty.len())
    }

    /// Saves, without the user having asked, the documents `window` shows that have unsaved
    /// changes; only those in `ids` when given. A document stays unsaved where saving could
    /// lose something: its file changed on disk or is gone, some of its bytes could not be
    /// read as text, or its text is from an earlier run. Returns the files that changed on disk.
    ///
    /// While the user is `typing` the text is saved as it is, so that no space vanishes under
    /// the cursor; the style of the file follows when they turn away.
    pub fn save_unasked(
        &self,
        window: &str,
        ids: Option<&[DocumentId]>,
        typing: bool,
    ) -> Result<Vec<String>> {
        self.save_left(window, ids, typing, &[])
    }

    /// [`Self::save_unasked`], but for documents that are at another version than `versions`
    /// says: the user is typing in them again, and it is no time to touch their text.
    pub fn save_left(
        &self,
        window: &str,
        ids: Option<&[DocumentId]>,
        typing: bool,
        versions: &[(DocumentId, u64)],
    ) -> Result<Vec<String>> {
        let shown = lock(&self.shadows)
            .opened
            .get(window)
            .cloned()
            .unwrap_or_default();
        let mut changed = Vec::new();
        let mut unsaved = self.manager.dirty_documents();
        if !typing {
            let due = lock(&self.styles.due).clone();
            unsaved.extend(due.into_iter().filter(|id| {
                let dirty = self.manager.snapshot(*id).is_none_or(|s| s.dirty);
                !dirty
            }));
        }
        for id in unsaved {
            if !shown.contains(&id) || ids.is_some_and(|ids| !ids.contains(&id)) {
                continue;
            }
            let Some(snapshot) = self.manager.snapshot(id) else {
                continue;
            };
            if versions
                .iter()
                .any(|(of, version)| *of == id && *version != snapshot.version)
            {
                continue;
            }
            if snapshot.lossy || lock(&self.recovery.restored).contains(&id) {
                continue;
            }
            match self.manager.untouched_on_disk(id, FALLBACK_ENCODING) {
                Ok(true) if typing => {
                    self.save_as_it_is(id)?;
                    lock(&self.styles.due).insert(id);
                }
                Ok(true) => {
                    self.apply_style(id, Some(snapshot.version));
                    self.save_as_it_is(id)?;
                }
                Ok(false) => changed.push(info(&snapshot).path),
                Err(error) => tracing::debug!(code = error.code(), "a document was not saved"),
            }
        }
        Ok(changed)
    }

    /// Saves the documents under `folder` with unsaved changes.
    pub fn save_under(&self, folder: &Path) -> Result<()> {
        for id in self.manager.dirty_documents() {
            let inside = self
                .manager
                .snapshot(id)
                .is_some_and(|snapshot| Path::new(&info(&snapshot).path).starts_with(folder));
            if inside {
                self.save(id)?;
            }
        }
        Ok(())
    }

    /// Opens the file at `path` for the IDE's own use, shown by no window: nobody is told, and
    /// the unsaved changes kept for it stay where they are. [`Self::give_back`] ends it.
    pub fn borrow_file(&self, path: &Path) -> Result<DocumentSnapshot> {
        let path = VfsPath::from_local(path)?;
        let snapshot = self.manager.open(&path, FALLBACK_ENCODING)?;
        lock(&self.shadows)
            .texts
            .entry(snapshot.id)
            .or_insert_with(|| snapshot.text.clone());
        Ok(snapshot)
    }

    /// Ends one [`Self::borrow_file`] of `id`.
    pub fn give_back(&self, id: DocumentId) -> Result<()> {
        self.release(id).map(drop)
    }

    /// Releases one open of `id` by `window`.
    pub fn close(&self, window: &str, id: DocumentId) -> Result<()> {
        {
            let mut shadows = lock(&self.shadows);
            let Some(opened) = shadows.opened.get_mut(window) else {
                return Ok(());
            };
            let Some(index) = opened.iter().position(|open| *open == id) else {
                return Ok(());
            };
            opened.remove(index);
        }
        let path = self
            .manager
            .snapshot(id)
            .map(|snapshot| info(&snapshot).path);
        if self.release(id)?
            && let (Some(path), Some(hook)) = (path, self.recovery.discarded.get())
        {
            hook(window, &path);
        }
        Ok(())
    }

    /// Releases everything `window` had open.
    pub fn window_closed(&self, window: &str) {
        let opened = lock(&self.shadows)
            .opened
            .remove(window)
            .unwrap_or_default();
        for id in opened {
            if let Err(error) = self.release(id) {
                tracing::warn!(code = error.code(), %error, "releasing a document failed");
            }
        }
    }

    /// Releases one open of `id`; whether that closed it for good.
    fn release(&self, id: DocumentId) -> Result<bool> {
        if !self.manager.close(id)? {
            return Ok(false);
        }
        lock(&self.shadows).texts.remove(&id);
        lock(&self.recovery.restored).remove(&id);
        for hook in lock(&self.closed.0).iter() {
            hook(id);
        }
        Ok(true)
    }

    /// Calls `hook` with the window and the document each time a window opens one.
    pub fn on_opened(&self, hook: impl Fn(&str, &DocumentSnapshot) + Send + Sync + 'static) {
        lock(&self.opened.0).push(Box::new(hook));
    }

    /// Calls `hook` with every change of an open document, in order, before the windows hear
    /// of it.
    pub fn on_changed(&self, hook: impl Fn(&ChangedParams) + Send + Sync + 'static) {
        lock(&self.changed.0).push(Box::new(hook));
    }

    /// Calls `hook` with every document that closes for good.
    pub fn on_closed(&self, hook: impl Fn(DocumentId) + Send + Sync + 'static) {
        lock(&self.closed.0).push(Box::new(hook));
    }

    /// Tells the session behind `endpoint` about every change.
    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    /// Adds the `document/*` methods of the session of `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("document/open", move |params, _context| {
            let params: OpenParams = from_value(params)?;
            if params.ask {
                this.ask_kind(&params.path)?;
            }
            if !params.as_text {
                this.refuse_binary(&params.path)?;
            }
            to_value(&this.open_requested(&label, &params.path)?)
        })?;
        self.bytes.serve(router)?;
        crate::file_formats::serve(self, router)?;
        let this = Arc::clone(self);
        router.request("document/text", move |params, _context| {
            let params: OpenParams = from_value(params)?;
            Ok(json!({ "text": this.readable(Path::new(&params.path))? }))
        })?;
        let this = Arc::clone(self);
        router.request("document/get", move |params, _context| {
            let params: IdParams = from_value(params)?;
            to_value(&this.get(params.id)?)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("document/edit", move |params, _context| {
            let params: EditParams = from_value(params)?;
            let source = params.source.unwrap_or_else(|| label.clone());
            let version = this.edit(
                &source,
                params.id,
                params.version,
                &params.changes,
                params.group.as_deref(),
            )?;
            Ok(json!({ "version": version }))
        })?;
        let this = Arc::clone(self);
        router.request("document/undo", move |params, _context| {
            let params: IdParams = from_value(params)?;
            this.undo(params.id)?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("document/redo", move |params, _context| {
            let params: IdParams = from_value(params)?;
            this.redo(params.id)?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("document/save", move |params, _context| {
            let params: IdParams = from_value(params)?;
            this.save(params.id)?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("documents/saveUnasked", move |params, _context| {
            let params: UnaskedParams = from_value(params)?;
            let changed = this.save_left(
                &label,
                params.ids.as_deref(),
                params.typing,
                &params.versions,
            )?;
            Ok(json!({ "changedOnDisk": changed }))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("document/close", move |params, _context| {
            let params: IdParams = from_value(params)?;
            this.close(&label, params.id)?;
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

/// Passes an accepted change on to every session, in UTF-16 offsets of the text before it.
fn forward(
    manager: &DocumentManager,
    shadows: &Mutex<Shadows>,
    listeners: &Listeners,
    hooks: &ChangedHooks,
    change: &DocumentChange,
) {
    let params = {
        let mut shadows = lock(shadows);
        let source = shadows.source.clone();
        let Some(before) = shadows.texts.get(&change.id) else {
            return;
        };
        let changes = match to_changes(before, &change.edits) {
            Ok(changes) => changes,
            Err(error) => {
                tracing::error!(code = error.code(), %error, "a document change does not fit its text");
                return;
            }
        };
        let Some(after) = manager.snapshot(change.id) else {
            return;
        };
        shadows.texts.insert(change.id, after.text.clone());
        ChangedParams {
            id: change.id,
            version: change.version,
            changes,
            origin: change.origin,
            // Only a window's own typing comes from it; undo and the like come from the core.
            source: source.filter(|_| change.origin == EditOrigin::User),
            // A reload is announced before the document counts as unchanged.
            dirty: after.dirty && change.origin != EditOrigin::Reload,
        }
    };
    for hook in lock(&hooks.0).iter() {
        hook(&params);
    }
    match serde_json::to_value(&params) {
        Ok(value) => listeners.notify(CHANGED, value),
        Err(error) => tracing::error!(%error, "a document change does not serialize"),
    }
}

#[cfg(test)]
#[path = "documents_test.rs"]
mod tests;
