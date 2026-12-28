//! What a project's runs left behind for the next time it is opened: how its tests last ended,
//! by run configuration, how each test ended before, whatever ran it, and the lines its latest
//! run with coverage went through.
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
use serde::Serialize;
use serde_json::{Value, json};

use crate::coverage::FileLines;
use crate::test_events::{Kind, Node, Status};

/// Of how many run configurations of a project the tests are kept.
const CONFIGURATIONS: u32 = 50;

/// How many ends of a test are kept.
const ENDS: u32 = 30;

/// How many ends of all tests of a project are kept.
const ENDS_OF_PROJECT: u32 = 200_000;

/// Of how many of a test's latest ends its steadiness is told.
const LATEST: u32 = 10;

const NAMESPACE: &str = "run-history";

const MIGRATIONS: &[Migration] = &[
    Migration {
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
    },
    Migration {
        version: 2,
        sql: "CREATE TABLE test_ends (
              id      INTEGER PRIMARY KEY,
              project TEXT NOT NULL,
              test    TEXT NOT NULL,
              ended   INTEGER NOT NULL,
              passed  INTEGER NOT NULL,
              millis  INTEGER
          );
          CREATE INDEX test_ends_by_test ON test_ends (project, test, id);",
    },
];

/// How a test ended once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct End {
    /// When, in milliseconds since 1970.
    pub ended: i64,
    pub passed: bool,
    pub millis: Option<i64>,
}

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

/// What `node` is known by in every run, whichever configuration it is of: where its runner says
/// it is, with its name as the cases of one method share a place; else its id.
fn known_by(node: &Node) -> String {
    match &node.location {
        Some(place) if !place.is_null() => format!("{place} {}", node.name),
        _ => node.id.clone(),
    }
}

/// Whether a test passes and fails by turns: how it ended changed at least twice, so one that
/// broke and was mended is not.
fn by_turns(ends: &[bool]) -> bool {
    ends.windows(2).filter(|pair| pair[0] != pair[1]).count() >= 2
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

    /// Adds how the tests of a run that ended at `ended` (milliseconds since 1970) did to what
    /// is known of each. Those that were skipped or did not finish tell nothing.
    pub fn add_ends(&self, root: &Path, ended: i64, nodes: &[Node]) -> Result<()> {
        let project = key(root);
        self.store.transaction(|db| {
            let mut add = db
                .prepare(
                    "INSERT INTO test_ends (project, test, ended, passed, millis)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )
                .map_err(|e| sql_error(&e))?;
            let mut forget = db
                .prepare(
                    "DELETE FROM test_ends WHERE project = ?1 AND test = ?2 AND id <=
                     (SELECT id FROM test_ends WHERE project = ?1 AND test = ?2
                      ORDER BY id DESC LIMIT 1 OFFSET ?3)",
                )
                .map_err(|e| sql_error(&e))?;
            for node in nodes {
                let passed = match (node.kind, node.status) {
                    (Kind::Test, Status::Passed) => true,
                    (Kind::Test, Status::Failed) => false,
                    _ => continue,
                };
                let test = known_by(node);
                let millis = node.millis.and_then(|millis| i64::try_from(millis).ok());
                add.execute(params![project, test, ended, passed, millis])
                    .map_err(|e| sql_error(&e))?;
                forget
                    .execute(params![project, test, ENDS])
                    .map_err(|e| sql_error(&e))?;
            }
            db.execute(
                "DELETE FROM test_ends WHERE project = ?1 AND id <=
                 (SELECT id FROM test_ends WHERE project = ?1
                  ORDER BY id DESC LIMIT 1 OFFSET ?2)",
                params![project, ENDS_OF_PROJECT],
            )
            .map(drop)
            .map_err(|e| sql_error(&e))
        })
    }

    /// How the test `node` ended, the latest last.
    pub fn ends(&self, root: &Path, node: &Node) -> Result<Vec<End>> {
        self.store.with(|db| {
            let mut statement = db
                .prepare(
                    "SELECT ended, passed, millis FROM test_ends
                     WHERE project = ?1 AND test = ?2 ORDER BY id",
                )
                .map_err(|e| sql_error(&e))?;
            statement
                .query_map(params![key(root), known_by(node)], |row| {
                    Ok(End {
                        ended: row.get(0)?,
                        passed: row.get(1)?,
                        millis: row.get(2)?,
                    })
                })
                .and_then(Iterator::collect)
                .map_err(|e| sql_error(&e))
        })
    }

    /// The ids of those of `nodes` that lately passed and failed by turns.
    pub fn unsteady(&self, root: &Path, nodes: &[Node]) -> Result<Vec<String>> {
        let project = key(root);
        self.store.with(|db| {
            let mut statement = db
                .prepare(
                    "SELECT passed FROM test_ends
                     WHERE project = ?1 AND test = ?2 ORDER BY id DESC LIMIT ?3",
                )
                .map_err(|e| sql_error(&e))?;
            let mut found = Vec::new();
            for node in nodes.iter().filter(|node| node.kind == Kind::Test) {
                let ends: Vec<bool> = statement
                    .query_map(params![project, known_by(node), LATEST], |row| row.get(0))
                    .and_then(Iterator::collect)
                    .map_err(|e| sql_error(&e))?;
                if by_turns(&ends) {
                    found.push(node.id.clone());
                }
            }
            Ok(found)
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
