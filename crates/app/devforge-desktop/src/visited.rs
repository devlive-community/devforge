//! The places of a project the user goes back to: the files opened and edited lately, and the
//! lines bookmarked. Both are kept in the application database, by project.
//!
//! Routes: `recentFiles/note {path, edited}` when a file is shown or typed in;
//! `recentFiles/list` → `[{path, name, folder, openedAt, editedAt}]`, the one shown last first,
//! without files that are gone; `bookmarks/list` → `[{path, name, folder, exists, items}]`;
//! `bookmarks/set {path, items: [{line, text}]}` replaces a file's (lines are 1-based, `text`
//! is the line's own, by which it is found again when the file changed elsewhere) and tells
//! the project's window with `bookmarks/changed`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use devforge_base::{Error, Result};
use devforge_protocol::Router;
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::projects::Shell;
use crate::sessions::{Windows, from_value, to_value};

/// Sent to a project's window when its bookmarks changed.
pub const BOOKMARKS_CHANGED: &str = "bookmarks/changed";

/// How many files of a project are remembered.
pub const LIMIT: usize = 50;
/// How much of a bookmarked line is kept, in characters.
const TEXT_LIMIT: usize = 200;

const NAMESPACE: &str = "visited";

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE recent_files (
              project   TEXT NOT NULL,
              path      TEXT NOT NULL,
              opened_at INTEGER NOT NULL,
              edited_at INTEGER,
              PRIMARY KEY (project, path)
          );
          CREATE TABLE bookmarks (
              project TEXT NOT NULL,
              path    TEXT NOT NULL,
              items   TEXT NOT NULL,
              PRIMARY KEY (project, path)
          );",
}];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentFile {
    pub path: String,
    pub name: String,
    /// The folder it is in, relative to the project when it is in there.
    pub folder: String,
    /// Milliseconds since the Unix epoch.
    pub opened_at: i64,
    pub edited_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    /// Counted from 1.
    pub line: u32,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkedFile {
    pub path: String,
    pub name: String,
    pub folder: String,
    pub exists: bool,
    pub items: Vec<Bookmark>,
}

#[derive(Debug, Deserialize)]
struct NoteParams {
    path: String,
    #[serde(default)]
    edited: bool,
}

#[derive(Debug, Deserialize)]
struct SetParams {
    path: String,
    items: Vec<Bookmark>,
}

/// See the module.
#[derive(Debug)]
pub struct Visited {
    store: Arc<Store>,
    shell: Arc<dyn Shell>,
    windows: Arc<Windows>,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// A file's name and its folder, relative to `root` when it is in there.
fn words(root: &Path, path: &str) -> (String, String) {
    let path = Path::new(path);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let folder = path.parent().unwrap_or(Path::new(""));
    let folder = folder.strip_prefix(root).unwrap_or(folder);
    (name.into_owned(), folder.display().to_string())
}

impl Visited {
    pub fn new(store: Arc<Store>, shell: Arc<dyn Shell>, windows: Arc<Windows>) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self {
            store,
            shell,
            windows,
        })
    }

    fn project(&self, window: &str) -> Result<PathBuf> {
        self.shell
            .project_of(window)
            .ok_or_else(|| Error::new("run.project.none"))
    }

    /// Records that `path` was shown, or typed in, at `at`.
    pub(crate) fn note(&self, root: &Path, path: &str, edited: bool, at: i64) -> Result<()> {
        let project = root.display().to_string();
        let limit = i64::try_from(LIMIT).unwrap_or(i64::MAX);
        self.store.transaction(|tx| {
            tx.execute(
                "INSERT INTO recent_files (project, path, opened_at, edited_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(project, path) DO UPDATE
                 SET opened_at = ?3, edited_at = COALESCE(?4, edited_at)",
                params![project, path, at, edited.then_some(at)],
            )
            .map_err(|e| sql_error(&e))?;
            tx.execute(
                "DELETE FROM recent_files WHERE project = ?1 AND path NOT IN (
                     SELECT path FROM recent_files WHERE project = ?1
                     ORDER BY opened_at DESC, path LIMIT ?2)",
                params![project, limit],
            )
            .map(drop)
            .map_err(|e| sql_error(&e))
        })
    }

    /// The files of the project at `root` shown lately and still there, the last one first.
    pub fn recent_files(&self, root: &Path) -> Result<Vec<RecentFile>> {
        let project = root.display().to_string();
        let rows: Vec<(String, i64, Option<i64>)> = self.store.with(|db| {
            let mut statement = db
                .prepare(
                    "SELECT path, opened_at, edited_at FROM recent_files WHERE project = ?1
                     ORDER BY opened_at DESC, path",
                )
                .map_err(|e| sql_error(&e))?;
            statement
                .query_map(params![project], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .and_then(Iterator::collect)
                .map_err(|e| sql_error(&e))
        })?;
        Ok(rows
            .into_iter()
            .filter(|(path, _, _)| Path::new(path).is_file())
            .map(|(path, opened_at, edited_at)| {
                let (name, folder) = words(root, &path);
                RecentFile {
                    path,
                    name,
                    folder,
                    opened_at,
                    edited_at,
                }
            })
            .collect())
    }

    /// The bookmarks of the project at `root`, by file. Those of a file that is gone stay, as
    /// it may come back with another branch.
    pub fn bookmarks(&self, root: &Path) -> Result<Vec<BookmarkedFile>> {
        let project = root.display().to_string();
        let rows: Vec<(String, String)> = self.store.with(|db| {
            let mut statement = db
                .prepare("SELECT path, items FROM bookmarks WHERE project = ?1 ORDER BY path")
                .map_err(|e| sql_error(&e))?;
            statement
                .query_map(params![project], |row| Ok((row.get(0)?, row.get(1)?)))
                .and_then(Iterator::collect)
                .map_err(|e| sql_error(&e))
        })?;
        let mut files = Vec::new();
        for (path, items) in rows {
            match serde_json::from_str(&items) {
                Ok(items) => {
                    let (name, folder) = words(root, &path);
                    files.push(BookmarkedFile {
                        exists: Path::new(&path).is_file(),
                        path,
                        name,
                        folder,
                        items,
                    });
                }
                Err(error) => {
                    tracing::warn!(%error, path, "unreadable bookmarks were left out");
                }
            }
        }
        Ok(files)
    }

    /// Replaces the bookmarks of `path` in the project at `root`.
    pub fn set_bookmarks(&self, root: &Path, path: &str, items: &[Bookmark]) -> Result<()> {
        let mut items: Vec<Bookmark> = items
            .iter()
            .map(|item| Bookmark {
                line: item.line,
                text: item.text.trim().chars().take(TEXT_LIMIT).collect(),
            })
            .collect();
        items.sort_by_key(|item| item.line);
        items.dedup_by_key(|item| item.line);
        let project = root.display().to_string();
        let text = serde_json::to_string(&items)
            .map_err(|e| Error::new("bookmarks.invalid").with("reason", e.to_string()))?;
        self.store.with(|db| {
            if items.is_empty() {
                db.execute(
                    "DELETE FROM bookmarks WHERE project = ?1 AND path = ?2",
                    params![project, path],
                )
            } else {
                db.execute(
                    "INSERT INTO bookmarks (project, path, items) VALUES (?1, ?2, ?3)
                     ON CONFLICT(project, path) DO UPDATE SET items = ?3",
                    params![project, path, text],
                )
            }
            .map(drop)
            .map_err(|e| sql_error(&e))
        })
    }

    /// Adds the `recentFiles/*` and `bookmarks/*` methods for `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("recentFiles/note", move |params, _context| {
            let params: NoteParams = from_value(params)?;
            this.note(&this.project(&label)?, &params.path, params.edited, now())?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("recentFiles/list", move |_params, _context| {
            to_value(&this.recent_files(&this.project(&label)?)?)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("bookmarks/list", move |_params, _context| {
            to_value(&this.bookmarks(&this.project(&label)?)?)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("bookmarks/set", move |params, _context| {
            let params: SetParams = from_value(params)?;
            this.set_bookmarks(&this.project(&label)?, &params.path, &params.items)?;
            this.windows.notify(&label, BOOKMARKS_CHANGED, Value::Null);
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "visited_test.rs"]
mod tests;
