//! Persistent history of finished tasks, so the task view survives restarts.

use devforge_base::{Error, Result};
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};
use serde::{Deserialize, Serialize};

use crate::manager::{LogLine, TaskInfo, TaskManager};

const NAMESPACE: &str = "tasks";

/// Log lines kept per archived task (the newest ones).
const ARCHIVED_LOG_LINES: usize = 500;

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE task_history (
              seq         INTEGER PRIMARY KEY AUTOINCREMENT,
              plugin      TEXT NOT NULL,
              title       TEXT NOT NULL,
              state       TEXT NOT NULL,
              finished_ms INTEGER NOT NULL,
              info        TEXT NOT NULL,
              logs        TEXT NOT NULL
          );
          CREATE INDEX task_history_finished ON task_history(finished_ms);",
}];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    /// Row id, increasing with archive order.
    pub seq: i64,
    pub info: TaskInfo,
    pub logs: Vec<LogLine>,
}

#[derive(Debug)]
pub struct TaskHistory<'a> {
    store: &'a Store,
}

fn encode_error(err: &serde_json::Error) -> Error {
    Error::new("tasks.history.encode-failed").with("reason", err.to_string())
}

impl<'a> TaskHistory<'a> {
    pub fn new(store: &'a Store) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self { store })
    }

    /// Moves every finished task out of `manager` into the history.
    pub fn archive_finished(&self, manager: &TaskManager) -> Result<usize> {
        let finished = manager.take_finished();
        let count = finished.len();
        self.store.transaction(|tx| {
            for (info, logs) in &finished {
                let tail = &logs[logs.len().saturating_sub(ARCHIVED_LOG_LINES)..];
                let state = serde_json::to_value(&info.state)
                    .ok()
                    .and_then(|v| v.get("state").and_then(|s| s.as_str()).map(String::from))
                    .unwrap_or_default();
                tx.execute(
                    "INSERT INTO task_history(plugin, title, state, finished_ms, info, logs)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        info.spec.plugin.as_str(),
                        info.spec.title,
                        state,
                        info.finished_ms.unwrap_or_default(),
                        serde_json::to_string(info).map_err(|e| encode_error(&e))?,
                        serde_json::to_string(tail).map_err(|e| encode_error(&e))?,
                    ],
                )
                .map_err(|err| sql_error(&err))?;
            }
            Ok(())
        })?;
        Ok(count)
    }

    /// The newest entries first. Rows that no longer parse are skipped.
    pub fn recent(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows: Vec<(i64, String, String)> = self.store.with(|conn| {
            let mut statement = conn
                .prepare("SELECT seq, info, logs FROM task_history ORDER BY seq DESC LIMIT ?1")
                .map_err(|err| sql_error(&err))?;
            statement
                .query_map(params![limit], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })
                .map_err(|err| sql_error(&err))?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|err| sql_error(&err))
        })?;
        Ok(rows
            .into_iter()
            .filter_map(|(seq, info, logs)| {
                Some(HistoryEntry {
                    seq,
                    info: serde_json::from_str(&info).ok()?,
                    logs: serde_json::from_str(&logs).ok()?,
                })
            })
            .collect())
    }

    /// Keeps only the newest `keep` entries.
    pub fn prune(&self, keep: usize) -> Result<usize> {
        let keep = i64::try_from(keep).unwrap_or(i64::MAX);
        self.store.with(|conn| {
            conn.execute(
                "DELETE FROM task_history WHERE seq NOT IN
                     (SELECT seq FROM task_history ORDER BY seq DESC LIMIT ?1)",
                params![keep],
            )
            .map_err(|err| sql_error(&err))
        })
    }
}

#[cfg(test)]
#[path = "history_test.rs"]
mod tests;
