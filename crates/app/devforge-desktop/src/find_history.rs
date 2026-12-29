//! What the user searched the project's files for, kept in the application database for all
//! projects: the last searches, each once.
//!
//! Routes: `search/history` → the texts, the last one first; `search/remember {text}`.

use std::sync::Arc;

use devforge_base::Result;
use devforge_protocol::Router;
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};
use serde::Deserialize;
use serde_json::Value;

use crate::sessions::{from_value, to_value};

/// How many searches are kept.
const KEPT: u32 = 30;
/// Longer texts are not kept, in characters.
const LONGEST: usize = 500;

const NAMESPACE: &str = "find-history";

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE find_history (
              id   INTEGER PRIMARY KEY AUTOINCREMENT,
              text TEXT NOT NULL UNIQUE
          );",
}];

#[derive(Debug, Deserialize)]
struct RememberParams {
    text: String,
}

/// See the module.
#[derive(Debug)]
pub struct FindHistory {
    store: Arc<Store>,
}

impl FindHistory {
    pub fn new(store: Arc<Store>) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self { store })
    }

    /// The last searches, the last one first.
    pub fn list(&self) -> Result<Vec<String>> {
        self.store.with(|db| {
            let mut statement = db
                .prepare("SELECT text FROM find_history ORDER BY id DESC")
                .map_err(|e| sql_error(&e))?;
            statement
                .query_map([], |row| row.get(0))
                .and_then(Iterator::collect)
                .map_err(|e| sql_error(&e))
        })
    }

    /// Keeps `text` as the last search; a blank or very long one is not kept.
    pub fn remember(&self, text: &str) -> Result<()> {
        if text.trim().is_empty() || text.chars().count() > LONGEST {
            return Ok(());
        }
        self.store.with(|db| {
            db.execute("DELETE FROM find_history WHERE text = ?1", params![text])
                .and_then(|_| {
                    db.execute("INSERT INTO find_history (text) VALUES (?1)", params![text])
                })
                .and_then(|_| {
                    db.execute(
                        "DELETE FROM find_history WHERE id NOT IN
                             (SELECT id FROM find_history ORDER BY id DESC LIMIT ?1)",
                        params![KEPT],
                    )
                })
                .map(|_| ())
                .map_err(|e| sql_error(&e))
        })
    }

    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("search/history", move |_params, _context| {
            to_value(&this.list()?)
        })?;
        let this = Arc::clone(self);
        router.request("search/remember", move |params, _context| {
            let params: RememberParams = from_value(params)?;
            this.remember(&params.text)?;
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "find_history_test.rs"]
mod tests;
