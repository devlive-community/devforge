//! Persists project snapshots so a project opens with its last known model immediately, while
//! importers refresh it in the background.

use devforge_base::{Error, Result};
use devforge_store::rusqlite::{OptionalExtension, params};
use devforge_store::{Migration, Store, sql_error};
use devforge_vfs::VfsPath;

use crate::model::Project;

const NAMESPACE: &str = "workspace";

/// Bumped whenever the serialized model changes incompatibly; older rows are discarded.
const FORMAT_VERSION: i64 = 1;

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE workspace_snapshots (
              root       TEXT PRIMARY KEY,
              format     INTEGER NOT NULL,
              saved_at   INTEGER NOT NULL,
              snapshot   TEXT NOT NULL
          );",
}];

/// Project snapshots keyed by project root.
#[derive(Debug)]
pub struct WorkspaceCache<'a> {
    store: &'a Store,
}

impl<'a> WorkspaceCache<'a> {
    pub fn new(store: &'a Store) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self { store })
    }

    pub fn save(&self, project: &Project) -> Result<()> {
        let snapshot = serde_json::to_string(project).map_err(|err| {
            Error::new("workspace.cache.encode-failed").with("reason", err.to_string())
        })?;
        let saved_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or_default();
        self.store.with(|conn| {
            conn.execute(
                "INSERT INTO workspace_snapshots(root, format, saved_at, snapshot)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(root) DO UPDATE SET format = excluded.format,
                     saved_at = excluded.saved_at, snapshot = excluded.snapshot",
                params![project.root.to_string(), FORMAT_VERSION, saved_at, snapshot],
            )
            .map(|_| ())
            .map_err(|err| sql_error(&err))
        })
    }

    /// The cached snapshot for `root`. Snapshots in an outdated format or that no longer parse
    /// are dropped and reported as absent: the importer rebuilds them.
    pub fn load(&self, root: &VfsPath) -> Result<Option<Project>> {
        let row: Option<(i64, String)> = self.store.with(|conn| {
            conn.query_row(
                "SELECT format, snapshot FROM workspace_snapshots WHERE root = ?1",
                params![root.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|err| sql_error(&err))
        })?;
        let Some((format, snapshot)) = row else {
            return Ok(None);
        };
        let parsed = (format == FORMAT_VERSION)
            .then(|| serde_json::from_str::<Project>(&snapshot).ok())
            .flatten();
        if parsed.is_none() {
            self.remove(root)?;
        }
        Ok(parsed)
    }

    pub fn remove(&self, root: &VfsPath) -> Result<()> {
        self.store.with(|conn| {
            conn.execute(
                "DELETE FROM workspace_snapshots WHERE root = ?1",
                params![root.to_string()],
            )
            .map(|_| ())
            .map_err(|err| sql_error(&err))
        })
    }
}

#[cfg(test)]
#[path = "cache_test.rs"]
mod tests;
