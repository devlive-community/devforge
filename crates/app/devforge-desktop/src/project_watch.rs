//! Watching the projects windows show, for what the core keeps about their files (the search
//! index): one watcher per project, shared by the windows that show it, stopped when the last
//! of them closes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use devforge_vfs::{FileWatcher, VfsChangeSet, VfsPath, WatchConfig};

use crate::sessions::lock;

/// Names the core leaves out of a project's files.
pub(crate) const HIDDEN: &[&str] = &[".git", ".hg", ".svn", ".DS_Store"];

type ChangeHook = Arc<dyn Fn(&Path, &VfsChangeSet) + Send + Sync>;

/// The projects watched for windows.
pub struct ProjectWatch {
    on_change: ChangeHook,
    /// The project root each watching window shows.
    windows: Mutex<HashMap<String, PathBuf>>,
    /// One watcher per project root, with how many windows use it.
    watchers: Mutex<HashMap<PathBuf, (FileWatcher, usize)>>,
}

impl std::fmt::Debug for ProjectWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectWatch")
            .field("windows", &lock(&self.windows).len())
            .finish_non_exhaustive()
    }
}

fn hidden(path: &VfsPath) -> bool {
    let text = path.to_string();
    HIDDEN
        .iter()
        .any(|name| text.contains(&format!("/{name}/")) || text.ends_with(&format!("/{name}")))
}

impl ProjectWatch {
    /// `on_change` is called (from a watcher thread) with the root of a watched project and its
    /// files that changed.
    pub fn new(on_change: impl Fn(&Path, &VfsChangeSet) + Send + Sync + 'static) -> Self {
        Self {
            on_change: Arc::new(on_change),
            windows: Mutex::new(HashMap::new()),
            watchers: Mutex::new(HashMap::new()),
        }
    }

    /// Starts watching `root` for `window`, once.
    pub fn watch(&self, window: &str, root: &Path) {
        let mut windows = lock(&self.windows);
        if windows.contains_key(window) {
            return;
        }
        let mut watchers = lock(&self.watchers);
        if let Some((_, users)) = watchers.get_mut(root) {
            *users += 1;
        } else {
            let (hook, of) = (Arc::clone(&self.on_change), root.to_path_buf());
            let started = FileWatcher::new(WatchConfig::default(), hidden, move |changes| {
                hook(&of, &changes)
            })
            .and_then(|mut watcher| watcher.watch(root).map(|()| watcher));
            match started {
                Ok(watcher) => {
                    watchers.insert(root.to_path_buf(), (watcher, 1));
                }
                Err(error) => {
                    tracing::warn!(code = error.code(), %error, "project files are not watched");
                    return;
                }
            }
        }
        windows.insert(window.to_string(), root.to_path_buf());
    }

    /// Stops watching for a window that closed.
    pub fn window_closed(&self, window: &str) {
        let Some(root) = lock(&self.windows).remove(window) else {
            return;
        };
        let mut watchers = lock(&self.watchers);
        let unused = watchers.get_mut(&root).is_some_and(|(_, users)| {
            *users -= 1;
            *users == 0
        });
        if unused {
            watchers.remove(&root);
        }
    }

    /// How many projects are watched.
    #[cfg(test)]
    pub fn watched(&self) -> usize {
        lock(&self.watchers).len()
    }
}

#[cfg(test)]
#[path = "project_watch_test.rs"]
mod tests;
