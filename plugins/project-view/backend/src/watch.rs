//! Watching the projects windows show: one watcher per project, shared by the windows that
//! show it, stopped when the last of them closes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_vfs::{FileWatcher, VfsPath, WatchConfig};

use crate::files::HIDDEN;

type ChangeHook = Arc<dyn Fn() + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// The projects watched for windows.
pub struct Watches {
    on_change: ChangeHook,
    /// The project root each watching window shows.
    windows: Mutex<HashMap<String, PathBuf>>,
    /// One watcher per project root, with how many windows use it.
    watchers: Mutex<HashMap<PathBuf, (FileWatcher, usize)>>,
}

impl std::fmt::Debug for Watches {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watches")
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

impl Watches {
    /// `on_change` is called (from a watcher thread) after files of a watched project changed.
    pub fn new(on_change: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            on_change: Arc::new(on_change),
            windows: Mutex::new(HashMap::new()),
            watchers: Mutex::new(HashMap::new()),
        }
    }

    /// Starts watching `root` for `window`, once. A project that cannot be watched is still
    /// shown; it just does not refresh by itself.
    pub fn watch(&self, window: &str, root: &Path) {
        let mut windows = lock(&self.windows);
        if windows.contains_key(window) {
            return;
        }
        let mut watchers = lock(&self.watchers);
        if let Some((_, users)) = watchers.get_mut(root) {
            *users += 1;
        } else {
            let hook = Arc::clone(&self.on_change);
            let started = FileWatcher::new(WatchConfig::default(), hidden, move |_changes| hook())
                .and_then(|mut watcher| watcher.watch(root).map(|()| watcher));
            match started {
                Ok(watcher) => {
                    watchers.insert(root.to_path_buf(), (watcher, 1));
                }
                Err(error) => {
                    eprintln!(
                        "devforge-project-view: {} is not watched: {error}",
                        root.display()
                    );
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
    pub fn watched(&self) -> usize {
        lock(&self.watchers).len()
    }
}

#[cfg(test)]
#[path = "watch_test.rs"]
mod tests;
