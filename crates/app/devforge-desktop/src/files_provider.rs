//! The platform's file tree data provider: the files of the project a window shows, one
//! folder level at a time, for declarative views (`source = { provider = "…files" }`).
//!
//! Folders come before files, each sorted by name ignoring case. Version control metadata is
//! left out. A search keeps the files whose name contains the text and the folders that do or
//! that hold such a file somewhere below; finding those scans the tree within a budget, past
//! which a folder is kept rather than guessed away.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use devforge_base::{Error, Result};
use devforge_vfs::{FileWatcher, VfsPath, WatchConfig};
use serde_json::{Value, json};

use crate::projects::Shell;
use crate::sessions::lock;
use crate::views::{Page, ViewProvider};

/// The provider name views use.
pub const FILES_PROVIDER: &str = "org.devlive.devforge.platform.files";

/// Names never shown.
pub(crate) const HIDDEN: &[&str] = &[".git", ".hg", ".svn", ".DS_Store"];

/// Entries a search may look at below one folder before it gives up and keeps the folder.
const SEARCH_BUDGET: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    path: PathBuf,
    name: String,
    dir: bool,
}

fn entries(dir: &Path) -> Result<Vec<Entry>> {
    let listing = fs::read_dir(dir).map_err(|e| {
        Error::new("files.unreadable")
            .with("path", dir.display().to_string())
            .with("reason", e.to_string())
    })?;
    let mut found: Vec<Entry> = listing
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if HIDDEN.contains(&name.as_str()) {
                return None;
            }
            // Follows links, so a linked folder lists like a folder.
            let dir = entry.path().is_dir();
            Some(Entry {
                path: entry.path(),
                name,
                dir,
            })
        })
        .collect();
    found.sort_by(|a, b| {
        b.dir
            .cmp(&a.dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(found)
}

/// Whether a file named like `query` lies below `dir`; `None` if the budget ran out.
fn contains_match(dir: &Path, query: &str, budget: &mut usize) -> Option<bool> {
    let Ok(listing) = entries(dir) else {
        return Some(false);
    };
    for entry in listing {
        if *budget == 0 {
            return None;
        }
        *budget -= 1;
        if entry.name.to_lowercase().contains(query) {
            return Some(true);
        }
        if entry.dir {
            match contains_match(&entry.path, query, budget) {
                Some(false) => {}
                other => return other,
            }
        }
    }
    Some(false)
}

fn item(entry: &Entry) -> Value {
    let has_children = entry.dir
        && fs::read_dir(&entry.path).is_ok_and(|mut listing| {
            listing.any(|e| {
                e.is_ok_and(|e| !HIDDEN.contains(&e.file_name().to_string_lossy().as_ref()))
            })
        });
    let path = entry.path.display().to_string();
    json!({
        "id": path,
        "name": entry.name,
        "path": path,
        "kind": if entry.dir { "dir" } else { "file" },
        "icon": if entry.dir { "folder" } else { file_icon(&entry.name) },
        "hasChildren": has_children,
    })
}

/// A built-in icon name for a file.
fn file_icon(name: &str) -> &'static str {
    match name.rsplit('.').next().map(str::to_lowercase).as_deref() {
        Some(
            "java" | "kt" | "rs" | "js" | "ts" | "tsx" | "jsx" | "py" | "go" | "c" | "cpp" | "h",
        ) => "file-code",
        Some("json" | "jsonc") => "file-json",
        Some("xml" | "yml" | "yaml" | "properties" | "toml") => "file-cog",
        Some("md" | "txt") => "file-text",
        Some("png" | "jpg" | "jpeg" | "gif" | "svg" | "webp") => "file-image",
        _ => "file",
    }
}

/// One page of the folder `parent` (the project root if `None`) of the project at `root`.
pub fn list(
    root: &Path,
    parent: Option<&str>,
    query: &str,
    offset: usize,
    limit: usize,
) -> Result<Page> {
    let dir = match parent {
        None => root.to_path_buf(),
        Some(parent) => {
            let path = PathBuf::from(parent);
            // Only folders inside the project, however the id is spelled.
            let inside = path
                .canonicalize()
                .ok()
                .zip(root.canonicalize().ok())
                .is_some_and(|(path, root)| path.starts_with(root));
            if !inside || !path.is_dir() {
                return Err(Error::new("view.item.unknown").with("item", parent));
            }
            path
        }
    };
    let query = query.trim().to_lowercase();
    let matching: Vec<Entry> = entries(&dir)?
        .into_iter()
        .filter(|entry| {
            if query.is_empty() || entry.name.to_lowercase().contains(&query) {
                return true;
            }
            entry.dir
                && contains_match(&entry.path, &query, &mut SEARCH_BUDGET.clone()) != Some(false)
        })
        .collect();
    Ok(Page {
        total: matching.len(),
        items: matching.iter().skip(offset).take(limit).map(item).collect(),
    })
}

type ChangeHook = Arc<dyn Fn() + Send + Sync>;

/// The provider: the files of each window's project, watched while some window shows them.
pub struct ProjectFiles {
    shell: Arc<dyn Shell>,
    on_change: ChangeHook,
    /// The project root each watching window shows.
    windows: Mutex<HashMap<String, PathBuf>>,
    /// One watcher per project root, with how many windows use it.
    watchers: Mutex<HashMap<PathBuf, (FileWatcher, usize)>>,
}

impl std::fmt::Debug for ProjectFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectFiles")
            .field("windows", &lock(&self.windows).len())
            .finish_non_exhaustive()
    }
}

impl ProjectFiles {
    /// `on_change` is called (from a watcher thread) after files of a watched project changed.
    pub fn new(shell: Arc<dyn Shell>, on_change: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            shell,
            on_change: Arc::new(on_change),
            windows: Mutex::new(HashMap::new()),
            watchers: Mutex::new(HashMap::new()),
        }
    }

    fn project(&self, window: &str) -> Result<PathBuf> {
        self.shell
            .project_of(window)
            .ok_or_else(|| Error::new("files.no-project").with("window", window))
    }

    /// Starts watching the project of `window`, once.
    fn watch(&self, window: &str, root: &Path) {
        let mut windows = lock(&self.windows);
        if windows.contains_key(window) {
            return;
        }
        let mut watchers = lock(&self.watchers);
        if let Some((_, users)) = watchers.get_mut(root) {
            *users += 1;
        } else {
            let hook = Arc::clone(&self.on_change);
            let started = FileWatcher::new(
                WatchConfig::default(),
                |path: &VfsPath| {
                    let text = path.to_string();
                    HIDDEN.iter().any(|name| {
                        text.contains(&format!("/{name}/")) || text.ends_with(&format!("/{name}"))
                    })
                },
                move |_changes| hook(),
            )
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

impl ViewProvider for ProjectFiles {
    fn page(
        &self,
        window: &str,
        parent: Option<&str>,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page> {
        let root = self.project(window)?;
        self.watch(window, &root);
        list(&root, parent, query, offset, limit)
    }
}

#[cfg(test)]
#[path = "files_provider_test.rs"]
mod tests;
