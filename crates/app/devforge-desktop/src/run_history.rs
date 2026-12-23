//! What a project's runs left behind for the next time it is opened: how its tests last ended,
//! by run configuration, and the lines its latest run with coverage went through.
//!
//! The page asks `run/pastTests` for the tests (see [`crate::executions`]); coverage answers as
//! it does for a run of this session (see [`crate::coverage`]).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use devforge_base::Result;
use devforge_store::rusqlite::{Connection, OptionalExtension, params};
use devforge_store::{Migration, Store, sql_error};
use serde_json::{Value, json};

use crate::coverage::FileLines;
use crate::test_events::Node;

/// Of how many run configurations of a project the tests are kept.
const CONFIGURATIONS: u32 = 50;

const NAMESPACE: &str = "run-history";

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE tests (
              project TEXT NOT NULL,
              name    TEXT NOT NULL,
              ended   INTEGER NOT NULL,
              nodes   TEXT NOT NULL,
              PRIMARY KEY (project, name)
          );
          CREATE TABLE coverage (
              project TEXT NOT NULL PRIMARY KEY,
              name    TEXT NOT NULL,
              started INTEGER NOT NULL,
              files   TEXT NOT NULL
          );",
}];

/// The coverage a run left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastCoverage {
    pub name: String,
    pub started: SystemTime,
    pub files: Vec<FileLines>,
}

#[derive(Debug)]
pub struct RunHistory {
    store: Arc<Store>,
}

fn key(root: &Path) -> String {
    root.display().to_string()
}

/// What is kept of a test: where it is and how it ended, not what it said.
fn kept(node: &Node) -> Value {
    json!({
        "id": node.id,
        "parent": node.parent,
        "name": node.name,
        "kind": node.kind,
        "status": node.status,
        "millis": null,
        "message": null,
        "trace": null,
        "expected": null,
        "actual": null,
        "location": node.location,
    })
}

/// `before` with `after` put over it.
fn merged(before: Vec<Value>, after: Vec<Value>) -> Vec<Value> {
    let mut nodes = before;
    let mut places: HashMap<String, usize> = nodes
        .iter()
        .enumerate()
        .filter_map(|(at, node)| Some((node["id"].as_str()?.to_string(), at)))
        .collect();
    for node in after {
        let id = node["id"].as_str().unwrap_or_default().to_string();
        match places.get(&id) {
            Some(&at) => nodes[at] = node,
            None => {
                places.insert(id, nodes.len());
                nodes.push(node);
            }
        }
    }
    nodes
}

fn nodes_of(db: &Connection, project: &str, name: &str) -> Result<Vec<Value>> {
    let text: Option<String> = db
        .query_row(
            "SELECT nodes FROM tests WHERE project = ?1 AND name = ?2",
            params![project, name],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| sql_error(&e))?;
    Ok(text
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default())
}

impl RunHistory {
    pub fn new(store: Arc<Store>) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self { store })
    }

    /// Keeps how the tests of a run of the configuration `name` ended. With `partial`, when
    /// only some of its tests ran, the others stay as they were.
    pub fn keep_tests(&self, root: &Path, name: &str, partial: bool, nodes: &[Node]) -> Result<()> {
        let project = key(root);
        let nodes: Vec<Value> = nodes.iter().map(kept).collect();
        self.store.transaction(|db| {
            let nodes = if partial {
                merged(nodes_of(db, &project, name)?, nodes)
            } else {
                nodes
            };
            // Counted, not timed: two runs may end within the clock's step.
            db.execute(
                "INSERT INTO tests (project, name, ended, nodes)
                 VALUES (?1, ?2, (SELECT COALESCE(MAX(ended), 0) + 1 FROM tests), ?3)
                 ON CONFLICT(project, name) DO UPDATE SET ended = excluded.ended, nodes = ?3",
                params![project, name, Value::Array(nodes).to_string()],
            )
            .map_err(|e| sql_error(&e))?;
            db.execute(
                "DELETE FROM tests WHERE project = ?1 AND name NOT IN
                 (SELECT name FROM tests WHERE project = ?1 ORDER BY ended DESC LIMIT ?2)",
                params![project, CONFIGURATIONS],
            )
            .map(drop)
            .map_err(|e| sql_error(&e))
        })
    }

    /// The kept tests of each configuration, the one that ended last at the end.
    pub fn tests(&self, root: &Path) -> Result<Vec<Value>> {
        self.store.with(|db| {
            let mut statement = db
                .prepare("SELECT nodes FROM tests WHERE project = ?1 ORDER BY ended")
                .map_err(|e| sql_error(&e))?;
            let found = statement
                .query_map(params![key(root)], |row| row.get::<_, String>(0))
                .map_err(|e| sql_error(&e))?;
            let mut runs = Vec::new();
            for text in found {
                let text = text.map_err(|e| sql_error(&e))?;
                runs.extend(serde_json::from_str::<Value>(&text));
            }
            Ok(runs)
        })
    }

    pub fn keep_coverage(&self, root: &Path, past: &PastCoverage) -> Result<()> {
        let started = past
            .started
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| i64::try_from(since.as_nanos()).unwrap_or(0));
        let files = json!(past.files).to_string();
        self.store.with(|db| {
            db.execute(
                "INSERT INTO coverage (project, name, started, files) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(project) DO UPDATE SET name = ?2, started = ?3, files = ?4",
                params![key(root), past.name, started, files],
            )
            .map(drop)
            .map_err(|e| sql_error(&e))
        })
    }

    pub fn coverage(&self, root: &Path) -> Result<Option<PastCoverage>> {
        let row: Option<(String, i64, String)> = self.store.with(|db| {
            db.query_row(
                "SELECT name, started, files FROM coverage WHERE project = ?1",
                params![key(root)],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(|e| sql_error(&e))
        })?;
        Ok(row.and_then(|(name, started, files)| {
            Some(PastCoverage {
                name,
                started: UNIX_EPOCH + Duration::from_nanos(u64::try_from(started).ok()?),
                files: serde_json::from_str(&files).ok()?,
            })
        }))
    }

    pub fn forget_coverage(&self, root: &Path) -> Result<()> {
        self.store.with(|db| {
            db.execute(
                "DELETE FROM coverage WHERE project = ?1",
                params![key(root)],
            )
            .map(drop)
            .map_err(|e| sql_error(&e))
        })
    }
}

#[cfg(test)]
#[path = "run_history_test.rs"]
mod tests;
