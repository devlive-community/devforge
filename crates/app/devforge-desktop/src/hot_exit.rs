//! Hot exit: unsaved changes outlive the application. Quitting (or closing a project window)
//! never forces a save; the next time the project opens, its editor tabs come back and so does
//! every unsaved change, also after a crash.
//!
//! The unsaved text of each document is backed up every few seconds while it changes, and
//! when its window closes or the application quits; a backup goes when the document is saved,
//! returns to its saved text, or is closed without saving. Each project window's editor
//! layout (`editor/saveSession`) is kept too, and handed back with the backups there are
//! (`editor/session`). Both live in the application database, per project (ADR-007: application
//! state is in SQLite).
//!
//! A backup is applied when its document is first opened again: the document opens with the
//! file's text and the backup replaces it as one change, so it shows unsaved and undo goes back
//! to the file.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use devforge_base::Result;
use devforge_protocol::Router;
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::documents::Documents;
use crate::projects::Shell;
use crate::sessions::{from_value, lock, to_value};
use crate::settings::{HOT_EXIT, SettingsService};

const NAMESPACE: &str = "hot-exit";

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: "CREATE TABLE unsaved_documents (
              project    TEXT NOT NULL,
              path       TEXT NOT NULL,
              text       TEXT NOT NULL,
              PRIMARY KEY (project, path)
          );
          CREATE TABLE editor_sessions (
              project TEXT PRIMARY KEY NOT NULL,
              layout  TEXT NOT NULL
          );",
    },
    // What a view of a project window looked like (the folders open in its tree), as the page
    // saved it.
    Migration {
        version: 2,
        sql: "CREATE TABLE view_states (
                  project TEXT NOT NULL,
                  view    TEXT NOT NULL,
                  state   TEXT NOT NULL,
                  PRIMARY KEY (project, view)
              );",
    },
];

/// The largest state a view may keep, in bytes of JSON.
pub const MAX_VIEW_STATE: usize = 256 * 1024;

/// How often changed documents are backed up.
pub const INTERVAL: Duration = Duration::from_secs(2);

/// What `editor/session` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// The layout the window last saved, as it saved it; `null` if none.
    pub layout: Value,
    /// Files with unsaved changes kept for the project.
    pub unsaved: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveParams {
    layout: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ViewParams {
    view: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaveViewParams {
    view: String,
    state: Value,
}

pub struct HotExit {
    store: Arc<Store>,
    documents: Arc<Documents>,
    shell: Arc<dyn Shell>,
    settings: Arc<SettingsService>,
    /// The version last backed up, by (project, path).
    backed: Mutex<HashMap<(String, String), u64>>,
    /// One backup pass at a time.
    passing: Mutex<()>,
}

impl std::fmt::Debug for HotExit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HotExit")
            .field("backed", &lock(&self.backed).len())
            .finish_non_exhaustive()
    }
}

impl HotExit {
    pub fn new(
        store: Arc<Store>,
        documents: Arc<Documents>,
        shell: Arc<dyn Shell>,
        settings: Arc<SettingsService>,
    ) -> Result<Arc<Self>> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        let hot_exit = Arc::new(Self {
            store,
            documents,
            shell,
            settings,
            backed: Mutex::new(HashMap::new()),
            passing: Mutex::new(()),
        });
        let (restorer, discarder) = (Arc::downgrade(&hot_exit), Arc::downgrade(&hot_exit));
        hot_exit
            .documents
            .set_restorer(move |window, path| restorer.upgrade()?.restore(window, path));
        hot_exit.documents.on_discarded(move |window, path| {
            if let Some(hot_exit) = discarder.upgrade() {
                hot_exit.discard(window, path);
            }
        });
        Ok(hot_exit)
    }

    /// Whether unsaved changes are kept (`system.hotExit`).
    pub fn enabled(&self) -> bool {
        self.settings
            .settings()
            .get(HOT_EXIT)
            .and_then(|value| value.as_bool())
            .unwrap_or(true)
    }

    /// Backs up changed documents every `interval` until `self` is dropped.
    pub fn start(self: &Arc<Self>, interval: Duration) {
        let weak: Weak<Self> = Arc::downgrade(self);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(interval);
                let Some(hot_exit) = weak.upgrade() else {
                    return;
                };
                hot_exit.flush();
            }
        });
    }

    fn project_of(&self, window: &str) -> Option<String> {
        self.shell
            .project_of(window)
            .map(|path| path.to_string_lossy().into_owned())
    }

    /// Backs up every document that changed since its last backup, and drops the backups of
    /// open documents that have nothing unsaved any more.
    pub fn flush(&self) {
        if !self.enabled() {
            return;
        }
        let _passing = lock(&self.passing);
        for document in self.documents.open_documents() {
            // Its backup may be about to be put back.
            if document.opening {
                continue;
            }
            let projects: Vec<String> = document
                .windows
                .iter()
                .filter_map(|window| self.project_of(window))
                .collect();
            for project in projects {
                let key = (project, document.path.clone());
                let backed = lock(&self.backed).get(&key).copied();
                let result = if document.dirty {
                    if backed == Some(document.version) {
                        continue;
                    }
                    let Ok(info) = self.documents.get(document.id) else {
                        continue;
                    };
                    self.write(&key.0, &key.1, &info.text).map(|()| {
                        lock(&self.backed).insert(key.clone(), document.version);
                    })
                } else if backed.is_some() {
                    self.delete(&key.0, &key.1).map(|()| {
                        lock(&self.backed).remove(&key);
                    })
                } else {
                    continue;
                };
                if let Err(error) = result {
                    tracing::warn!(code = error.code(), %error, "an unsaved document was not backed up");
                }
            }
        }
    }

    /// The backup to open `path` with in `window`, if there is one.
    fn restore(&self, window: &str, path: &str) -> Option<String> {
        if !self.enabled() {
            return None;
        }
        let project = self.project_of(window)?;
        let found = self.store.with(|db| {
            let mut statement = db
                .prepare("SELECT text FROM unsaved_documents WHERE project = ?1 AND path = ?2")
                .map_err(|e| sql_error(&e))?;
            let mut rows = statement
                .query_map(params![project, path], |row| row.get::<_, String>(0))
                .map_err(|e| sql_error(&e))?;
            rows.next().transpose().map_err(|e| sql_error(&e))
        });
        let text = found.unwrap_or_else(|error| {
            tracing::warn!(code = error.code(), %error, "an unsaved document is unreadable");
            None
        })?;
        // Kept until the document is saved or discarded, whatever version it reaches.
        lock(&self.backed).insert((project, path.to_string()), u64::MAX);
        Some(text)
    }

    /// Forgets the backup of `path` closed without saving in `window`.
    fn discard(&self, window: &str, path: &str) {
        let Some(project) = self.project_of(window) else {
            return;
        };
        if let Err(error) = self.delete(&project, path) {
            tracing::warn!(code = error.code(), %error, "a discarded backup stayed");
        }
        lock(&self.backed).remove(&(project, path.to_string()));
    }

    fn write(&self, project: &str, path: &str, text: &str) -> Result<()> {
        self.store.with(|db| {
            db.execute(
                "INSERT INTO unsaved_documents (project, path, text) VALUES (?1, ?2, ?3)
                 ON CONFLICT(project, path) DO UPDATE SET text = ?3",
                params![project, path, text],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        })
    }

    fn delete(&self, project: &str, path: &str) -> Result<()> {
        self.store.with(|db| {
            db.execute(
                "DELETE FROM unsaved_documents WHERE project = ?1 AND path = ?2",
                params![project, path],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        })
    }

    /// The saved layout and the unsaved files of `project`.
    pub fn session(&self, project: &str) -> Result<Session> {
        self.store.with(|db| {
            let layout = db
                .prepare("SELECT layout FROM editor_sessions WHERE project = ?1")
                .and_then(|mut statement| {
                    let mut rows =
                        statement.query_map(params![project], |row| row.get::<_, String>(0))?;
                    rows.next().transpose()
                })
                .map_err(|e| sql_error(&e))?;
            let unsaved = if self.enabled() {
                let mut statement = db
                    .prepare("SELECT path FROM unsaved_documents WHERE project = ?1 ORDER BY path")
                    .map_err(|e| sql_error(&e))?;
                let rows = statement
                    .query_map(params![project], |row| row.get::<_, String>(0))
                    .map_err(|e| sql_error(&e))?;
                rows.collect::<std::result::Result<Vec<_>, _>>()
                    .map_err(|e| sql_error(&e))?
            } else {
                Vec::new()
            };
            Ok(Session {
                layout: layout
                    .and_then(|text| serde_json::from_str(&text).ok())
                    .unwrap_or(Value::Null),
                unsaved,
            })
        })
    }

    pub fn save_layout(&self, project: &str, layout: &Value) -> Result<()> {
        let text = layout.to_string();
        self.store.with(|db| {
            db.execute(
                "INSERT INTO editor_sessions (project, layout) VALUES (?1, ?2)
                 ON CONFLICT(project) DO UPDATE SET layout = ?2",
                params![project, text],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        })
    }

    /// What view `view` of `project` last saved; `null` if nothing.
    pub fn view_state(&self, project: &str, view: &str) -> Result<Value> {
        self.store.with(|db| {
            let text = db
                .prepare("SELECT state FROM view_states WHERE project = ?1 AND view = ?2")
                .and_then(|mut statement| {
                    let mut rows = statement
                        .query_map(params![project, view], |row| row.get::<_, String>(0))?;
                    rows.next().transpose()
                })
                .map_err(|e| sql_error(&e))?;
            Ok(text
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or(Value::Null))
        })
    }

    /// Keeps `state` for view `view` of `project`; `null` forgets it. A state over
    /// [`MAX_VIEW_STATE`] is refused with `views.state-too-large`.
    pub fn save_view_state(&self, project: &str, view: &str, state: &Value) -> Result<()> {
        if state.is_null() {
            return self.store.with(|db| {
                db.execute(
                    "DELETE FROM view_states WHERE project = ?1 AND view = ?2",
                    params![project, view],
                )
                .map(|_| ())
                .map_err(|e| sql_error(&e))
            });
        }
        let text = state.to_string();
        if text.len() > MAX_VIEW_STATE {
            return Err(devforge_base::Error::new("views.state-too-large")
                .with("max", MAX_VIEW_STATE.to_string()));
        }
        self.store.with(|db| {
            db.execute(
                "INSERT INTO view_states (project, view, state) VALUES (?1, ?2, ?3)
                 ON CONFLICT(project, view) DO UPDATE SET state = ?3",
                params![project, view, text],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        })
    }

    /// Adds `editor/session`, `editor/saveSession`, `views/state` and `views/saveState` for
    /// the session of `window`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("editor/session", move |_params, _context| {
            let Some(project) = this.project_of(&label) else {
                return to_value(&Session {
                    layout: Value::Null,
                    unsaved: Vec::new(),
                });
            };
            to_value(&this.session(&project)?)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("editor/saveSession", move |params, _context| {
            let params: SaveParams = from_value(params)?;
            if let Some(project) = this.project_of(&label) {
                this.save_layout(&project, &params.layout)?;
            }
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("views/state", move |params, _context| {
            let params: ViewParams = from_value(params)?;
            match this.project_of(&label) {
                Some(project) => this.view_state(&project, &params.view),
                None => Ok(Value::Null),
            }
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("views/saveState", move |params, _context| {
            let params: SaveViewParams = from_value(params)?;
            if let Some(project) = this.project_of(&label) {
                this.save_view_state(&project, &params.view, &params.state)?;
            }
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "hot_exit_test.rs"]
mod tests;
