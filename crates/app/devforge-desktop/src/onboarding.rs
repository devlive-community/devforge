//! The first run: the welcome window offers the packs of the catalog (Java, Spring, …) so the
//! user starts with the stacks they work in. It is offered once, and only when the catalog
//! has a pack that is not installed.

use std::sync::Arc;

use devforge_base::Result;
use devforge_protocol::Router;
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};
use serde_json::{Value, json};

use crate::plugins::Plugins;

const NAMESPACE: &str = "onboarding";

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE onboarding (
              step TEXT PRIMARY KEY NOT NULL,
              done INTEGER NOT NULL
          );",
}];

/// The step offering stacks.
const STACKS: &str = "stacks";

#[derive(Debug)]
pub struct Onboarding {
    store: Arc<Store>,
    plugins: Arc<Plugins>,
}

impl Onboarding {
    pub fn new(store: Arc<Store>, plugins: Arc<Plugins>) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self { store, plugins })
    }

    fn done(&self) -> bool {
        self.store
            .with(|db| {
                db.query_row(
                    "SELECT done FROM onboarding WHERE step = ?1",
                    params![STACKS],
                    |row| row.get::<_, bool>(0),
                )
                .or_else(|error| match error {
                    devforge_store::rusqlite::Error::QueryReturnedNoRows => Ok(false),
                    other => Err(other),
                })
                .map_err(|e| sql_error(&e))
            })
            .unwrap_or_else(|error| {
                tracing::warn!(code = error.code(), %error, "the onboarding state is unreadable");
                true
            })
    }

    /// Whether to offer the stacks now.
    pub fn should_offer(&self) -> bool {
        !self.done() && !self.plugins.catalog_packs().is_empty()
    }

    /// The user chose (or skipped); not offered again.
    pub fn finish(&self) -> Result<()> {
        self.store.with(|db| {
            db.execute(
                "INSERT INTO onboarding (step, done) VALUES (?1, 1)
                 ON CONFLICT(step) DO UPDATE SET done = 1",
                params![STACKS],
            )
            .map(|_| ())
            .map_err(|e| sql_error(&e))
        })
    }

    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("onboarding/state", move |_params, _context| {
            Ok(json!({ "offerStacks": this.should_offer() }))
        })?;
        let this = Arc::clone(self);
        router.request("onboarding/finish", move |_params, _context| {
            this.finish()?;
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "onboarding_test.rs"]
mod tests;
