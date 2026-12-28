//! The Local History plugin: a snapshot of each file of the disk when a window opens it in an
//! editor (`platform.document.opened`) and each time it is saved (`platform.document.saved`),
//! kept in the plugin's data folder (see [`store`]) for the days the `retentionDays` setting
//! says, at most [`KEEP_PER_FILE`] per file. Files the IDE deletes are kept as they were just
//! before (`deleting`), and the history of a file goes with it when the IDE moves it. A snapshot equal to the file's newest one is not
//! taken again; files over [`MAX_SIZE`] or not text are left out.
//!
//! Its window (`ui/history/index.js`) calls:
//!
//! - `history` (`{path}`) → `{path, entries: [{id, time, label, size}]}`, newest first;
//! - `compare` (`{id}`) → `{path, before, after}`: the snapshot and the file as it is now;
//! - `restore` (`{id}`): the file takes the snapshot's content back, after a snapshot of what
//!   it was (`restore`); only for files of the caller's project.
//!
//! - `folder` (`{path?, deleted?}`) → `{path, entries: [{id, path, name, time, label, size,
//!   gone}], marks: [{id, time, name}]}`: the newest [`MOST_ENTRIES`] of the files under a folder,
//!   else of the project, only of files deleted when `deleted`;
//! - `restoreDeleted` (`{path?, time}`) → `{restored}`: the files under it deleted together then
//!   come back, those not there now;
//! - `mark` (`{name}`): names this moment in the project's history.
//!
//! After a snapshot the window hears [`CHANGED`] (`{path}`).

pub mod store;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, Plugin, UiCaller};
use serde_json::{Value, json};

use crate::store::{Label, Store};

/// The event of a file opened in an editor (`{window, path}`).
pub const OPENED: &str = "platform.document.opened";
/// The event of a file saved from its editor (`{path}`).
pub const SAVED: &str = "platform.document.saved";
/// The event of a file or folder renamed or moved (`{from, to}`).
pub const MOVED: &str = "platform.files.moved";
/// The topic the window hears on after a snapshot.
pub const CHANGED: &str = "changed";
/// The most snapshots shown of a folder.
pub const MOST_ENTRIES: usize = 500;
/// The most files kept when a folder is deleted, and how long that may take.
const MOST_DELETED: usize = 5_000;
const DELETING_FOR: Duration = Duration::from_secs(3);
/// Folders whose files are made again rather than written, and so not kept when deleted.
const MADE: &[&str] = &[
    ".git",
    ".gradle",
    ".venv",
    "__pycache__",
    "node_modules",
    "target",
];
/// Files larger than this are not kept.
pub const MAX_SIZE: usize = 4 * 1024 * 1024;
/// The most snapshots kept of one file.
pub const KEEP_PER_FILE: usize = 200;
/// How many days snapshots are kept when the setting says nothing.
pub const DEFAULT_RETENTION_DAYS: i64 = 7;
/// Snapshots taken between two prunings.
const PRUNE_EVERY: u32 = 100;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Milliseconds since 1970.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Whether `bytes` look like text: no NUL in their first 8000 bytes.
pub fn is_text(bytes: &[u8]) -> bool {
    !bytes[..bytes.len().min(8000)].contains(&0)
}

#[derive(Debug, serde::Deserialize)]
struct PathArgs {
    path: PathBuf,
}

#[derive(Debug, serde::Deserialize)]
struct FolderArgs {
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    deleted: bool,
}

#[derive(Debug, serde::Deserialize)]
struct DeletedArgs {
    #[serde(default)]
    path: Option<PathBuf>,
    time: i64,
}

#[derive(Debug, serde::Deserialize)]
struct MarkArgs {
    name: String,
}

/// The files of `paths` and under them, without what [`MADE`] names.
fn files_of(paths: &[PathBuf], until: Instant) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut left: Vec<PathBuf> = paths.iter().rev().cloned().collect();
    while let Some(path) = left.pop() {
        if files.len() >= MOST_DELETED || Instant::now() > until {
            break;
        }
        let Ok(kind) = path.symlink_metadata().map(|m| m.file_type()) else {
            continue;
        };
        if kind.is_file() {
            files.push(path);
        } else if kind.is_dir()
            && !path
                .file_name()
                .is_some_and(|name| MADE.iter().any(|made| name == *made))
            && let Ok(entries) = std::fs::read_dir(&path)
        {
            left.extend(entries.flatten().map(|entry| entry.path()));
        }
    }
    files
}

#[derive(Debug, serde::Deserialize)]
struct IdArgs {
    id: i64,
}

fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T> {
    serde_json::from_value(params)
        .map_err(|e| Error::new("history.bad-request").with("reason", e.to_string()))
}

fn text(path: &Path, bytes: Vec<u8>) -> Result<String> {
    String::from_utf8(bytes)
        .map_err(|_| Error::new("history.binary").with("path", path.display().to_string()))
}

/// The plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct HistoryPlugin {
    /// Where the store is, when not the plugin's data folder (tests).
    dir: Option<PathBuf>,
    store: OnceLock<std::result::Result<Store, Error>>,
    /// Snapshots since the last pruning; `None` before the first.
    taken: Mutex<Option<u32>>,
}

impl HistoryPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// A plugin keeping its snapshots in `dir`.
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            dir: Some(dir.to_path_buf()),
            ..Self::default()
        }
    }

    fn store(&self) -> Result<&Store> {
        self.store
            .get_or_init(|| {
                let dir = self
                    .dir
                    .clone()
                    .or_else(|| {
                        std::env::var_os("DEVFORGE_PLUGIN_DATA")
                            .filter(|v| !v.is_empty())
                            .map(PathBuf::from)
                    })
                    .ok_or_else(|| Error::new("history.no-data"))?;
                Store::open(&dir)
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// How many days snapshots are kept: the setting, else the default.
    fn retention_days(host: Option<&Host>) -> i64 {
        // Settings are named with their section: the plugin's short name.
        host.and_then(|h| h.setting("local-history.retentionDays").ok().flatten())
            .and_then(|v| v.as_i64())
            .filter(|days| *days >= 1)
            .unwrap_or(DEFAULT_RETENTION_DAYS)
    }

    /// Takes a snapshot of the file at `path` as it is on disk; whether one was taken.
    pub fn snapshot(&self, host: Option<&Host>, path: &Path, label: Label) -> Result<bool> {
        let taken = self.take(path, label, now())?;
        if taken {
            self.maybe_prune(host, self.store()?);
            Self::tell(host, path);
        }
        Ok(taken)
    }

    /// The window looks again at what it shows of `path`.
    fn tell(host: Option<&Host>, path: &Path) {
        if let Some(host) = host
            && let Err(error) = host.emit(None, CHANGED, json!({ "path": path }))
        {
            eprintln!("local-history: the window was not told of a snapshot: {error}");
        }
    }

    /// Keeps the files at and under `paths`, which are about to be deleted.
    pub fn deleting(&self, host: Option<&Host>, paths: &[PathBuf]) -> Result<usize> {
        // One time for all of them, so that they can come back together.
        let (time, until) = (now(), Instant::now() + DELETING_FOR);
        let mut kept = 0;
        for file in files_of(paths, until) {
            if Instant::now() > until {
                break;
            }
            match self.take(&file, Label::Delete, time) {
                Ok(taken) => kept += usize::from(taken),
                Err(error) => eprintln!("local-history: {} is not kept: {error}", file.display()),
            }
        }
        if kept > 0 {
            for path in paths {
                Self::tell(host, path);
            }
        }
        Ok(kept)
    }

    fn take(&self, path: &Path, label: Label, time: i64) -> Result<bool> {
        if !path.is_absolute() {
            return Ok(false);
        }
        let Ok(metadata) = std::fs::metadata(path) else {
            return Ok(false);
        };
        if !metadata.is_file() || metadata.len() > MAX_SIZE as u64 {
            return Ok(false);
        }
        let bytes = std::fs::read(path).map_err(|e| {
            Error::new("history.io")
                .with("path", path.display().to_string())
                .with("reason", e.to_string())
        })?;
        if !is_text(&bytes) {
            return Ok(false);
        }
        Ok(self.store()?.record(path, &bytes, label, time)?.is_some())
    }

    /// Prunes at the first snapshot and every [`PRUNE_EVERY`] after.
    fn maybe_prune(&self, host: Option<&Host>, store: &Store) {
        let mut taken = self
            .taken
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let due = taken.is_none_or(|n| n + 1 >= PRUNE_EVERY);
        *taken = Some(if due { 0 } else { taken.unwrap_or(0) + 1 });
        drop(taken);
        if due {
            let before = now() - Self::retention_days(host) * DAY_MS;
            if let Err(error) = store.prune(before, KEEP_PER_FILE) {
                eprintln!("local-history: old snapshots were not pruned: {error}");
            }
        }
    }

    /// Answers a call of the window of `project`.
    pub fn handle(
        &self,
        host: Option<&Host>,
        project: Option<&Path>,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        match method {
            "history" => {
                let PathArgs { path } = parse(params)?;
                let entries = self.store()?.list(&path)?;
                let marks = match project {
                    Some(root) => self.store()?.marks(root)?,
                    None => Vec::new(),
                };
                Ok(json!({ "path": path, "entries": entries, "marks": marks }))
            }
            "folder" => {
                let FolderArgs { path, deleted } = parse(params)?;
                let root = project.ok_or_else(|| Error::new("history.no-project"))?;
                let folder = path.unwrap_or_else(|| root.to_path_buf());
                let entries: Vec<Value> = self
                    .store()?
                    .under(&folder, deleted, MOST_ENTRIES)?
                    .into_iter()
                    .map(|found| {
                        let path = Path::new(&found.path);
                        let name = path.strip_prefix(&folder).unwrap_or(path);
                        json!({
                            "id": found.entry.id,
                            "path": found.path,
                            "name": name,
                            "time": found.entry.time,
                            "label": found.entry.label,
                            "size": found.entry.size,
                            "gone": !path.exists(),
                        })
                    })
                    .collect();
                let marks = self.store()?.marks(root)?;
                Ok(json!({ "path": folder, "entries": entries, "marks": marks }))
            }
            "restoreDeleted" => {
                let DeletedArgs { path, time } = parse(params)?;
                let root = project.ok_or_else(|| Error::new("history.no-project"))?;
                let path = path.unwrap_or_else(|| root.to_path_buf());
                let mut restored = 0;
                let store = self.store()?;
                for id in store.deleted_at(&path, time)? {
                    let (file, bytes) = store.content(id)?;
                    if !file.starts_with(root) {
                        return Err(Error::new("history.outside-project")
                            .with("path", file.display().to_string()));
                    }
                    if file.symlink_metadata().is_err() {
                        write(&file, &bytes)?;
                        self.snapshot(host, &file, Label::Save)?;
                        restored += 1;
                    }
                }
                Ok(json!({ "restored": restored }))
            }
            "mark" => {
                let MarkArgs { name } = parse(params)?;
                let root = project.ok_or_else(|| Error::new("history.no-project"))?;
                let name = name.trim();
                if name.is_empty() {
                    return Err(Error::new("history.no-name"));
                }
                self.store()?.mark(root, name, now())?;
                Self::tell(host, root);
                Ok(Value::Null)
            }
            "compare" => {
                let IdArgs { id } = parse(params)?;
                let (path, bytes) = self.store()?.content(id)?;
                let before = text(&path, bytes)?;
                let after = match std::fs::read(&path) {
                    Ok(now) => text(&path, now)?,
                    Err(_) => String::new(),
                };
                Ok(json!({ "path": path, "before": before, "after": after }))
            }
            "restore" => {
                let IdArgs { id } = parse(params)?;
                let store = self.store()?;
                let (path, bytes) = store.content(id)?;
                let inside = project.is_some_and(|root| path.starts_with(root));
                if !inside {
                    return Err(Error::new("history.outside-project")
                        .with("path", path.display().to_string()));
                }
                self.snapshot(host, &path, Label::Restore)?;
                write(&path, &bytes)?;
                self.snapshot(host, &path, Label::Save)?;
                Ok(Value::Null)
            }
            _ => Err(Error::new("plugin.ui.unsupported").with("method", method)),
        }
    }
}

/// Writes `bytes` to `path` whole: beside it first, then in its place.
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let io = |e: std::io::Error| {
        Error::new("history.io")
            .with("path", path.display().to_string())
            .with("reason", e.to_string())
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let partial = path.with_file_name(format!(".{name}.restore.{}", std::process::id()));
    std::fs::write(&partial, bytes).map_err(io)?;
    if let Ok(metadata) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&partial, metadata.permissions());
    }
    std::fs::rename(&partial, path).map_err(io)
}

impl Plugin for HistoryPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if method != "deleting" {
            return Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method));
        }
        #[derive(serde::Deserialize)]
        struct Paths {
            paths: Vec<PathBuf>,
        }
        let Paths { paths } = parse(args)?;
        self.deleting(Some(cx.host()), &paths)?;
        Ok(Value::Null)
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        if topic == MOVED {
            let path = |name: &str| event.get(name).and_then(Value::as_str).map(Path::new);
            if let (Some(from), Some(to)) = (path("from"), path("to")) {
                match self.store().and_then(|store| store.moved(from, to)) {
                    Ok(()) => Self::tell(Some(cx.host()), to),
                    Err(error) => {
                        eprintln!(
                            "local-history: {} was not followed: {error}",
                            from.display()
                        );
                    }
                }
            }
            return;
        }
        let label = match topic {
            OPENED => Label::Open,
            SAVED => Label::Save,
            _ => return,
        };
        let Some(path) = event.get("path").and_then(Value::as_str) else {
            return;
        };
        if let Err(error) = self.snapshot(Some(cx.host()), Path::new(path), label) {
            eprintln!("local-history: no snapshot of {path}: {error}");
        }
    }

    fn ui_request(&self, cx: &Cx, caller: &UiCaller, method: &str, params: Value) -> Result<Value> {
        self.handle(Some(cx.host()), caller.project.as_deref(), method, params)
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
