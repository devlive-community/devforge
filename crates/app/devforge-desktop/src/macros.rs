//! The editor's macros, kept for the user in the application database: the last one recorded,
//! which has no name, and those given one. What a step is, only the page knows
//! (frontend/editor/src/macro.ts).
//!
//! Routes: `macros/list` → `[{id, name, steps}]`, the last one recorded first, then by name;
//! `macros/record {steps}` replaces the last one; `macros/save {name, steps}` replaces the one
//! of that name; `macros/delete {id}`.

use std::sync::Arc;

use devforge_base::{Error, Result};
use devforge_protocol::Router;
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sessions::{from_value, to_value};

/// How long a name may be, in characters.
const NAME_LIMIT: usize = 100;

const NAMESPACE: &str = "macros";

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE macros (
              id    INTEGER PRIMARY KEY,
              name  TEXT NOT NULL UNIQUE,
              steps TEXT NOT NULL
          );",
}];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Macro {
    pub id: i64,
    /// Empty for the last one recorded.
    pub name: String,
    pub steps: Value,
}

#[derive(Debug, Deserialize)]
struct SaveParams {
    #[serde(default)]
    name: String,
    steps: Vec<Value>,
}

#[derive(Debug, Deserialize)]
struct DeleteParams {
    id: i64,
}

/// See the module.
#[derive(Debug)]
pub struct Macros {
    store: Arc<Store>,
}

impl Macros {
    pub fn new(store: Arc<Store>) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self { store })
    }

    pub fn list(&self) -> Result<Vec<Macro>> {
        let rows: Vec<(i64, String, String)> = self.store.with(|db| {
            let mut statement = db
                .prepare("SELECT id, name, steps FROM macros ORDER BY name")
                .map_err(|e| sql_error(&e))?;
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .and_then(Iterator::collect)
                .map_err(|e| sql_error(&e))
        })?;
        Ok(rows
            .into_iter()
            .map(|(id, name, steps)| Macro {
                id,
                name,
                steps: serde_json::from_str(&steps).unwrap_or_else(|_| Value::Array(Vec::new())),
            })
            .collect())
    }

    fn keep(&self, name: &str, steps: Vec<Value>) -> Result<()> {
        let steps = Value::Array(steps).to_string();
        self.store.with(|db| {
            db.execute(
                "INSERT INTO macros (name, steps) VALUES (?1, ?2)
                 ON CONFLICT (name) DO UPDATE SET steps = excluded.steps",
                params![name, steps],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        })
    }

    /// Keeps `steps` as the last macro recorded.
    pub fn record(&self, steps: Vec<Value>) -> Result<()> {
        self.keep("", steps)
    }

    /// Keeps `steps` under `name`.
    pub fn save(&self, name: &str, steps: Vec<Value>) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > NAME_LIMIT {
            return Err(Error::new("macros.name-invalid").with("most", NAME_LIMIT.to_string()));
        }
        self.keep(name, steps)
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        self.store.with(|db| {
            db.execute("DELETE FROM macros WHERE id = ?1", params![id])
                .map(|_| ())
                .map_err(|e| sql_error(&e))
        })
    }

    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("macros/list", move |_params, _context| {
            to_value(&this.list()?)
        })?;
        let this = Arc::clone(self);
        router.request("macros/record", move |params, _context| {
            let params: SaveParams = from_value(params)?;
            this.record(params.steps)?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("macros/save", move |params, _context| {
            let params: SaveParams = from_value(params)?;
            this.save(&params.name, params.steps)?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("macros/delete", move |params, _context| {
            let params: DeleteParams = from_value(params)?;
            this.delete(params.id)?;
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "macros_test.rs"]
mod tests;
