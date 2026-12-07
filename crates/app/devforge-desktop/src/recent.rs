//! Recently opened projects, kept in the application database.
//!
//! Pinned projects come first, then the others by when they were last opened. The list is
//! capped; the oldest unpinned entries go first.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use devforge_base::Result;
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};
use serde::{Deserialize, Serialize};

const NAMESPACE: &str = "recent-projects";

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE recent_projects (
              path      TEXT PRIMARY KEY NOT NULL,
              name      TEXT NOT NULL,
              opened_at INTEGER NOT NULL,
              pinned    INTEGER NOT NULL DEFAULT 0
          );",
}];

/// How many projects the list keeps.
pub const LIMIT: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentProject {
    pub path: String,
    pub name: String,
    /// The path for display: the home directory shortened to `~`.
    pub display_path: String,
    /// Milliseconds since the Unix epoch.
    pub opened_at: i64,
    pub pinned: bool,
    /// Whether the directory is still there.
    pub exists: bool,
}

#[derive(Debug)]
pub struct RecentProjects {
    store: Arc<Store>,
    home: Option<PathBuf>,
}

/// The project's name: its directory's name.
pub fn project_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// `path` with `home` shortened to `~`.
pub fn display_path(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

impl RecentProjects {
    pub fn new(store: Arc<Store>, home: Option<PathBuf>) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self { store, home })
    }

    /// The recent projects whose name or path contains `query` (ignoring case); all of them
    /// for an empty query.
    pub fn search(&self, query: &str) -> Result<Vec<RecentProject>> {
        let query = query.trim().to_lowercase();
        let mut found = self.list()?;
        if !query.is_empty() {
            found.retain(|project| {
                project.name.to_lowercase().contains(&query)
                    || project.display_path.to_lowercase().contains(&query)
            });
        }
        Ok(found)
    }

    pub fn list(&self) -> Result<Vec<RecentProject>> {
        let rows: Vec<(String, String, i64, bool)> = self.store.with(|connection| {
            let mut statement = connection
                .prepare(
                    "SELECT path, name, opened_at, pinned FROM recent_projects
                     ORDER BY pinned DESC, opened_at DESC, path",
                )
                .map_err(|e| sql_error(&e))?;
            statement
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .and_then(Iterator::collect)
                .map_err(|e| sql_error(&e))
        })?;
        Ok(rows
            .into_iter()
            .map(|(path, name, opened_at, pinned)| {
                let location = Path::new(&path);
                RecentProject {
                    display_path: display_path(location, self.home.as_deref()),
                    exists: location.is_dir(),
                    path,
                    name,
                    opened_at,
                    pinned,
                }
            })
            .collect())
    }

    /// Records that `path` was just opened.
    pub fn opened(&self, path: &Path) -> Result<()> {
        self.opened_at(path, now())
    }

    pub(crate) fn opened_at(&self, path: &Path, at: i64) -> Result<()> {
        let path_text = path.display().to_string();
        self.store.transaction(|tx| {
            tx.execute(
                "INSERT INTO recent_projects(path, name, opened_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(path) DO UPDATE SET name = excluded.name, opened_at = excluded.opened_at",
                params![path_text, project_name(path), at],
            )
            .map_err(|e| sql_error(&e))?;
            let limit = i64::try_from(LIMIT).unwrap_or(i64::MAX);
            tx.execute(
                "DELETE FROM recent_projects WHERE pinned = 0 AND path NOT IN (
                     SELECT path FROM recent_projects
                     ORDER BY pinned DESC, opened_at DESC, path LIMIT ?1)",
                params![limit],
            )
            .map_err(|e| sql_error(&e))?;
            Ok(())
        })
    }

    pub fn remove(&self, path: &str) -> Result<()> {
        self.store.with(|connection| {
            connection
                .execute("DELETE FROM recent_projects WHERE path = ?1", params![path])
                .map_err(|e| sql_error(&e))?;
            Ok(())
        })
    }

    pub fn set_pinned(&self, path: &str, pinned: bool) -> Result<()> {
        self.store.with(|connection| {
            connection
                .execute(
                    "UPDATE recent_projects SET pinned = ?2 WHERE path = ?1",
                    params![path, pinned],
                )
                .map_err(|e| sql_error(&e))?;
            Ok(())
        })
    }
}

#[cfg(test)]
#[path = "recent_test.rs"]
mod tests;
