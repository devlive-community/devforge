//! The Local History plugin: a snapshot of each file of the disk when a window opens it in an
//! editor (`platform.document.opened`) and each time it is saved (`platform.document.saved`),
//! kept in the plugin's data folder (see [`store`]) for the days the `retentionDays` setting
//! says, at most [`KEEP_PER_FILE`] per file. A snapshot equal to the file's newest one is not
//! taken again; files over [`MAX_SIZE`] or not text are left out.
//!
//! Its window (`ui/history/index.js`) calls:
//!
//! - `history` (`{path}`) → `{path, entries: [{id, time, label, size}]}`, newest first;
//! - `compare` (`{id}`) → `{path, before, after}`: the snapshot and the file as it is now;
//! - `restore` (`{id}`): the file takes the snapshot's content back, after a snapshot of what
//!   it was (`restore`); only for files of the caller's project.
//!
//! After a snapshot the window hears [`CHANGED`] (`{path}`).

pub mod store;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, Plugin, UiCaller};
use serde_json::{Value, json};

use crate::store::{Label, Store};

/// The event of a file opened in an editor (`{window, path}`).
pub const OPENED: &str = "platform.document.opened";
/// The event of a file saved from its editor (`{path}`).
pub const SAVED: &str = "platform.document.saved";
/// The topic the window hears on after a snapshot.
pub const CHANGED: &str = "changed";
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
        let store = self.store()?;
        let taken = store.record(path, &bytes, label, now())?.is_some();
        if taken {
            self.maybe_prune(host, store);
            if let Some(host) = host
                && let Err(error) = host.emit(None, CHANGED, json!({ "path": path }))
            {
                eprintln!("local-history: the window was not told of a snapshot: {error}");
            }
        }
        Ok(taken)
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
                Ok(json!({ "path": path, "entries": entries }))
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
    fn event(&self, cx: &Cx, topic: &str, event: Value) {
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
