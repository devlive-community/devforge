//! File watching: raw OS events are debounced and coalesced into [`VfsChangeSet`]s.
//!
//! A burst of events (a branch checkout, a build writing hundreds of files) becomes one change
//! set once the file system has been quiet for [`WatchConfig::quiet`], or after at most
//! [`WatchConfig::max_latency`] while events keep arriving. Within a set each path appears once
//! with its net effect: created-then-deleted files vanish, deleted-then-created files are
//! reported as modified.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use notify::event::{EventKind, ModifyKind, RenameMode};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};

use crate::path::VfsPath;

/// One raw observation about a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Created,
    Modified,
    Removed,
}

/// The net changes of one debounced batch, each list sorted by path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VfsChangeSet {
    pub created: Vec<VfsPath>,
    pub modified: Vec<VfsPath>,
    pub deleted: Vec<VfsPath>,
}

impl VfsChangeSet {
    pub fn is_empty(&self) -> bool {
        self.created.is_empty() && self.modified.is_empty() && self.deleted.is_empty()
    }

    pub fn len(&self) -> usize {
        self.created.len() + self.modified.len() + self.deleted.len()
    }
}

/// Folds raw observations into net per-path changes.
#[derive(Debug, Default)]
pub struct ChangeCoalescer {
    pending: HashMap<VfsPath, ChangeKind>,
}

impl ChangeCoalescer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn push(&mut self, path: VfsPath, kind: ChangeKind) {
        use ChangeKind::{Created, Modified, Removed};
        let next = match (self.pending.get(&path), kind) {
            (None, kind) => Some(kind),
            (Some(Created), Created | Modified) => Some(Created),
            (Some(Created), Removed) => None,
            (Some(Modified), Created | Modified) => Some(Modified),
            (Some(Modified | Removed), Removed) => Some(Removed),
            (Some(Removed), Created | Modified) => Some(Modified),
        };
        match next {
            Some(kind) => {
                self.pending.insert(path, kind);
            }
            None => {
                self.pending.remove(&path);
            }
        }
    }

    /// Takes the accumulated changes, leaving the coalescer empty.
    pub fn flush(&mut self) -> VfsChangeSet {
        let mut set = VfsChangeSet::default();
        for (path, kind) in self.pending.drain() {
            match kind {
                ChangeKind::Created => set.created.push(path),
                ChangeKind::Modified => set.modified.push(path),
                ChangeKind::Removed => set.deleted.push(path),
            }
        }
        set.created.sort();
        set.modified.sort();
        set.deleted.sort();
        set
    }
}

/// Timing of the debouncer.
#[derive(Debug, Clone, Copy)]
pub struct WatchConfig {
    /// Flush after this long without new events.
    pub quiet: Duration,
    /// Flush at the latest this long after the first event of a batch.
    pub max_latency: Duration,
}

impl Default for WatchConfig {
    fn default() -> Self {
        Self {
            quiet: Duration::from_millis(50),
            max_latency: Duration::from_millis(500),
        }
    }
}

type Ignore = Box<dyn Fn(&VfsPath) -> bool + Send>;
type Sink = Box<dyn FnMut(VfsChangeSet) + Send>;

/// Watches local directories recursively and delivers debounced change sets to a callback on
/// a dedicated thread. Dropping the watcher stops it.
pub struct FileWatcher {
    watcher: RecommendedWatcher,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for FileWatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileWatcher").finish_non_exhaustive()
    }
}

impl FileWatcher {
    /// `ignore` filters paths before coalescing (build outputs, VCS metadata, ...).
    pub fn new(
        config: WatchConfig,
        ignore: impl Fn(&VfsPath) -> bool + Send + 'static,
        sink: impl FnMut(VfsChangeSet) + Send + 'static,
    ) -> Result<Self> {
        let (sender, receiver) = mpsc::channel::<(VfsPath, ChangeKind)>();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            match event {
                Ok(event) => {
                    for change in translate(&event) {
                        // The receiver only disappears when the watcher is being dropped.
                        let _ = sender.send(change);
                    }
                }
                Err(error) => tracing::warn!(%error, "file watcher error"),
            }
        })
        .map_err(|err| Error::new("vfs.watch.start-failed").with("reason", err.to_string()))?;
        let worker = thread::Builder::new()
            .name("devforge-vfs-watch".into())
            .spawn(move || debounce(&receiver, config, Box::new(ignore), Box::new(sink)))
            .map_err(|err| Error::new("vfs.watch.start-failed").with("reason", err.to_string()))?;
        Ok(Self {
            watcher,
            worker: Some(worker),
        })
    }

    pub fn watch(&mut self, root: &Path) -> Result<()> {
        self.watcher
            .watch(root, RecursiveMode::Recursive)
            .map_err(|err| {
                Error::new("vfs.watch.failed")
                    .with("path", root.display().to_string())
                    .with("reason", err.to_string())
            })
    }

    pub fn unwatch(&mut self, root: &Path) -> Result<()> {
        self.watcher.unwatch(root).map_err(|err| {
            Error::new("vfs.watch.failed")
                .with("path", root.display().to_string())
                .with("reason", err.to_string())
        })
    }
}

impl Drop for FileWatcher {
    fn drop(&mut self) {
        // Replacing the OS watcher drops its event handler and with it the channel sender,
        // which ends the debounce thread.
        if let Ok(idle) = notify::recommended_watcher(|_: notify::Result<notify::Event>| {}) {
            drop(std::mem::replace(&mut self.watcher, idle));
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn debounce(
    receiver: &mpsc::Receiver<(VfsPath, ChangeKind)>,
    config: WatchConfig,
    ignore: Ignore,
    mut sink: Sink,
) {
    let mut coalescer = ChangeCoalescer::new();
    let mut batch_start: Option<Instant> = None;
    loop {
        let timeout = match batch_start {
            None => Duration::from_secs(3600),
            Some(start) => config
                .quiet
                .min(config.max_latency.saturating_sub(start.elapsed())),
        };
        match receiver.recv_timeout(timeout) {
            Ok((path, kind)) => {
                if !ignore(&path) {
                    coalescer.push(path, kind);
                    batch_start.get_or_insert_with(Instant::now);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if batch_start.take().is_some() {
                    let set = coalescer.flush();
                    if !set.is_empty() {
                        sink(set);
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                let set = coalescer.flush();
                if !set.is_empty() {
                    sink(set);
                }
                return;
            }
        }
    }
}

/// Maps an OS event to raw observations on VFS paths.
fn translate(event: &notify::Event) -> Vec<(VfsPath, ChangeKind)> {
    let kinds: Vec<ChangeKind> = match event.kind {
        EventKind::Create(_) => vec![ChangeKind::Created; event.paths.len()],
        EventKind::Remove(_) => vec![ChangeKind::Removed; event.paths.len()],
        EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
            vec![ChangeKind::Removed; event.paths.len()]
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::To)) => {
            vec![ChangeKind::Created; event.paths.len()]
        }
        EventKind::Modify(ModifyKind::Name(RenameMode::Both)) if event.paths.len() == 2 => {
            vec![ChangeKind::Removed, ChangeKind::Created]
        }
        EventKind::Access(_) => Vec::new(),
        // Other modifications and ambiguous renames: decide by whether the path still exists.
        _ => event
            .paths
            .iter()
            .map(|path| {
                if path.exists() {
                    ChangeKind::Modified
                } else {
                    ChangeKind::Removed
                }
            })
            .collect(),
    };
    event
        .paths
        .iter()
        .zip(kinds)
        // The file a save goes through is no news, its target is.
        .filter(|(path, _)| {
            !path
                .file_name()
                .is_some_and(|name| crate::half_saved(&name.to_string_lossy()))
        })
        .filter_map(|(path, kind)| Some((VfsPath::from_local(path).ok()?, kind)))
        .collect()
}

#[cfg(test)]
#[path = "watch_test.rs"]
mod tests;
