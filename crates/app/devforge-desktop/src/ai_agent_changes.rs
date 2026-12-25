//! The agent's changes the user has not looked at yet: each file with the text it had before,
//! until its changes are accepted or put back. The editor compares the file with that text and
//! marks what differs; accepting a part takes it into the text, so nothing is left to mark once
//! the two are the same.
//!
//! This is beside the session's checkpoints: those go back over whole steps, whatever was
//! accepted.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_base::{Error, Result};
use devforge_refactor::{Before, Category, ChangeSet, FileChange, Operation, TextChange, Undo};
use devforge_store::rusqlite::params;
use devforge_store::{Store, sql_error};
use serde::Serialize;

/// Reads a file as the editor has it, else the disk; `None` when there is none.
type Read<'a> = &'a dyn Fn(&Path) -> Option<String>;

/// A file the agent changed, as listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    /// The whole path.
    pub path: PathBuf,
    /// `added`, `deleted` or `modified`.
    pub status: &'static str,
}

/// What a file is compared with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Base {
    /// Empty for a new file.
    pub text: String,
    /// Whether the agent made the file.
    pub added: bool,
}

/// A file as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Kept {
    path: PathBuf,
    session: i64,
    /// Its text before the agent's changes; `None` when there was no file.
    base: Option<String>,
}

/// Whether two texts are the same but for how their lines end.
fn alike(a: &str, b: &str) -> bool {
    a == b || a.replace("\r\n", "\n") == b.replace("\r\n", "\n")
}

fn same(base: Option<&str>, now: Option<&str>) -> bool {
    match (base, now) {
        (Some(base), Some(now)) => alike(base, now),
        (None, None) => true,
        _ => false,
    }
}

/// One replacement turning `now` into `then`: what lies between their common ends.
fn replacement(now: &str, then: &str) -> TextChange {
    let start: usize = now
        .chars()
        .zip(then.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let tail: usize = now[start..]
        .chars()
        .rev()
        .zip(then[start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let end = now.len() - tail;
    TextChange {
        id: String::new(),
        start,
        end,
        old: Some(now[start..end].to_string()),
        text: then[start..then.len() - tail].to_string(),
        category: Category::Code,
    }
}

/// The files waiting to be looked at.
#[derive(Debug)]
pub struct AgentChanges {
    store: Arc<Store>,
}

impl AgentChanges {
    pub const TABLE: &'static str = "CREATE TABLE ai_agent_change (
              path TEXT PRIMARY KEY,
              workspace TEXT NOT NULL,
              session INTEGER NOT NULL,
              base TEXT
          );
          CREATE INDEX ai_agent_change_workspace ON ai_agent_change (workspace);
          ALTER TABLE ai_agent_session ADD COLUMN put_back TEXT NOT NULL DEFAULT '[]';";

    pub fn new(store: Arc<Store>) -> Self {
        Self { store }
    }

    fn rows(&self, workspace: Option<&Path>) -> Result<Vec<Kept>> {
        self.store.with(|db| {
            let mut query = db
                .prepare(
                    "SELECT path, session, base FROM ai_agent_change
                     WHERE ?1 IS NULL OR workspace = ?1 ORDER BY path",
                )
                .map_err(|e| sql_error(&e))?;
            let rows = query
                .query_map(params![workspace.map(Path::to_string_lossy)], |row| {
                    Ok(Kept {
                        path: PathBuf::from(row.get::<_, String>(0)?),
                        session: row.get(1)?,
                        base: row.get(2)?,
                    })
                })
                .map_err(|e| sql_error(&e))?;
            rows.collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|e| sql_error(&e))
        })
    }

    fn forget(&self, path: &Path) -> Result<()> {
        self.store.with(|db| {
            db.execute(
                "DELETE FROM ai_agent_change WHERE path = ?1",
                params![path.to_string_lossy()],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        })
    }

    fn put(&self, workspace: &Path, kept: &Kept) -> Result<()> {
        self.store.with(|db| {
            db.execute(
                "INSERT OR REPLACE INTO ai_agent_change (path, workspace, session, base)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    kept.path.to_string_lossy(),
                    workspace.to_string_lossy(),
                    kept.session,
                    kept.base
                ],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        })
    }

    /// Takes in what a step of `session` did (`undo` takes it back): a file's text before is
    /// kept when it is not already, and follows the file when it moves.
    pub fn record(&self, workspace: &Path, session: i64, undo: &Undo) -> Result<()> {
        let kept = self.rows(Some(workspace))?;
        for change in undo.net() {
            let known = kept.iter().find(|k| k.path == change.original);
            if change.original != change.path {
                self.forget(&change.original)?;
            }
            let base = match (known, change.before) {
                (Some(known), _) => known.base.clone(),
                (None, Before::Missing) => None,
                (None, Before::Text { text }) => Some(text),
                // Only moved: its text has nothing to look at.
                (None, Before::Same) => continue,
            };
            self.put(
                workspace,
                &Kept {
                    path: change.path,
                    session,
                    base,
                },
            )?;
        }
        Ok(())
    }

    /// Follows `undo`, which took steps back: moved files are where they were again.
    pub fn taken_back(&self, workspace: &Path, undo: &Undo) -> Result<()> {
        let kept = self.rows(Some(workspace))?;
        for change in undo.net() {
            if change.original == change.path {
                continue;
            }
            if let Some(known) = kept.iter().find(|k| k.path == change.path) {
                self.forget(&change.path)?;
                self.put(
                    workspace,
                    &Kept {
                        path: change.original,
                        ..known.clone()
                    },
                )?;
            }
        }
        Ok(())
    }

    /// The files of `workspace` with changes to look at. One that is as it was again is let go of.
    pub fn list(&self, workspace: &Path, read: Read<'_>) -> Result<Vec<ChangedFile>> {
        let mut files = Vec::new();
        for kept in self.rows(Some(workspace))? {
            let now = read(&kept.path);
            if same(kept.base.as_deref(), now.as_deref()) {
                self.forget(&kept.path)?;
                continue;
            }
            files.push(ChangedFile {
                status: match (&kept.base, &now) {
                    (None, _) => "added",
                    (_, None) => "deleted",
                    _ => "modified",
                },
                path: kept.path,
            });
        }
        Ok(files)
    }

    fn find(&self, path: &Path) -> Result<Option<Kept>> {
        let rows = self.rows(None)?;
        if let Some(at) = rows.iter().position(|k| k.path == path) {
            return Ok(rows.into_iter().nth(at));
        }
        // The editor may know the file by another name of its folder.
        let Ok(real) = path.canonicalize() else {
            return Ok(None);
        };
        Ok(rows
            .into_iter()
            .find(|k| k.path.canonicalize().is_ok_and(|p| p == real)))
    }

    /// What `path` is compared with, or `None` when nothing of it waits.
    pub fn base(&self, path: &Path) -> Result<Option<Base>> {
        Ok(self.find(path)?.map(|kept| Base {
            added: kept.base.is_none(),
            text: kept.base.unwrap_or_default(),
        }))
    }

    /// Accepts what makes `base` of the text kept of `path`; all of it without a `base`.
    pub fn accept(&self, path: &Path, base: Option<String>, read: Read<'_>) -> Result<()> {
        let Some(kept) = self.find(path)? else {
            return Ok(());
        };
        match base {
            Some(base) if !same(Some(&base), read(&kept.path).as_deref()) => {
                self.store.with(|db| {
                    db.execute(
                        "UPDATE ai_agent_change SET base = ?2 WHERE path = ?1",
                        params![kept.path.to_string_lossy(), base],
                    )
                    .map(|_| ())
                    .map_err(|e| sql_error(&e))
                })
            }
            _ => self.forget(&kept.path),
        }
    }

    /// The change set that puts `path` back as it was, with the session that changed it.
    /// `None` when nothing of it waits or it is as it was.
    pub fn restoring(&self, path: &Path, read: Read<'_>) -> Result<Option<(i64, ChangeSet)>> {
        let Some(kept) = self.find(path)? else {
            return Ok(None);
        };
        let operation = match (&kept.base, read(&kept.path)) {
            (None, None) => return Ok(None),
            (None, Some(_)) => Operation::Delete,
            (Some(base), None) => Operation::Create { text: base.clone() },
            (Some(base), Some(now)) if alike(base, &now) => return Ok(None),
            (Some(base), Some(now)) => Operation::Edit {
                edits: vec![replacement(&now, base)],
            },
        };
        Ok(Some((
            kept.session,
            ChangeSet {
                title: "ai.agent.changeTitle".into(),
                changes: vec![FileChange {
                    id: String::new(),
                    path: kept.path,
                    operation,
                }],
                ..ChangeSet::default()
            },
        )))
    }

    /// Remembers that the user put changes of `session` in `file` back, for its next task.
    pub fn note_put_back(&self, session: i64, file: &str) -> Result<()> {
        let mut files = self.put_back(session)?;
        if files.iter().any(|f| f == file) {
            return Ok(());
        }
        files.push(file.to_string());
        self.write_put_back(session, &files)
    }

    fn write_put_back(&self, session: i64, files: &[String]) -> Result<()> {
        let files = serde_json::to_string(files)
            .map_err(|e| Error::new("ai.session-invalid").with("reason", e.to_string()))?;
        self.store.with(|db| {
            db.execute(
                "UPDATE ai_agent_session SET put_back = ?2 WHERE id = ?1",
                params![session, files],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        })
    }

    fn put_back(&self, session: i64) -> Result<Vec<String>> {
        self.store.with(|db| {
            let mut query = db
                .prepare("SELECT put_back FROM ai_agent_session WHERE id = ?1")
                .map_err(|e| sql_error(&e))?;
            let mut rows = query
                .query_map(params![session], |row| row.get::<_, String>(0))
                .map_err(|e| sql_error(&e))?;
            let text = rows.next().transpose().map_err(|e| sql_error(&e))?;
            Ok(text
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default())
        })
    }

    /// The files of [`Self::note_put_back`], told once.
    pub fn take_put_back(&self, session: i64) -> Result<Vec<String>> {
        let files = self.put_back(session)?;
        if !files.is_empty() {
            self.write_put_back(session, &[])?;
        }
        Ok(files)
    }

    /// The session whose changes of `path` wait.
    pub fn session_of(&self, path: &Path) -> Result<Option<i64>> {
        Ok(self.find(path)?.map(|kept| kept.session))
    }
}

#[cfg(test)]
#[path = "ai_agent_changes_test.rs"]
mod tests;
