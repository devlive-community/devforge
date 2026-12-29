//! The toolchains known on this machine, kept in the plugin's own SQLite database, with one
//! default per kind.
//!
//! A folder holds one toolchain of a kind: adding one whose home another of the kind already has
//! replaces that one.
//! Toolchains whose folder has gone are kept (an unplugged drive comes back) and listed as
//! missing; they never answer a requirement.
//!
//! A project (by its folder) has at most one toolchain of each kind ([`Registry::bind`]); the
//! binding outlives the toolchain, which answers nothing once it is gone. What the user chose
//! for a project ([`Registry::choose`]) goes before what it was given.
//!
//! Errors: `toolchain.home-missing` (`home`), `toolchain.unknown` (`id`), and the storage's
//! `store.*` codes.

use std::path::Path;

use devforge_base::{Error, Result};
use devforge_store::rusqlite::{OptionalExtension, params};
use devforge_store::{Migration, Store, sql_error};
use serde::Serialize;

use crate::model::{Arch, Toolchain, ToolchainId, ToolchainKind, ToolchainRequirement};

/// The plugin's namespace in its database.
const NAMESPACE: &str = "toolchains";

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: "CREATE TABLE toolchains (
              id   TEXT PRIMARY KEY,
              kind TEXT NOT NULL,
              home TEXT NOT NULL,
              data TEXT NOT NULL
          );
          CREATE INDEX toolchains_kind ON toolchains (kind);
          CREATE TABLE toolchain_defaults (
              kind TEXT PRIMARY KEY,
              id   TEXT NOT NULL
          );",
    },
    Migration {
        version: 2,
        sql: "CREATE TABLE project_toolchains (
                  project TEXT NOT NULL,
                  kind    TEXT NOT NULL,
                  id      TEXT NOT NULL,
                  PRIMARY KEY (project, kind)
              );",
    },
    Migration {
        version: 3,
        sql: "CREATE TABLE project_choices (
                  project TEXT NOT NULL,
                  kind    TEXT NOT NULL,
                  id      TEXT NOT NULL,
                  PRIMARY KEY (project, kind)
              );",
    },
    // The version written to the project's file with the choice: what was changed there since
    // counts more than the choice.
    Migration {
        version: 4,
        sql: "ALTER TABLE project_choices ADD COLUMN filed TEXT;",
    },
];

/// A toolchain as listed: with whether its folder is still there and whether it is its kind's
/// default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    #[serde(flatten)]
    pub toolchain: Toolchain,
    pub missing: bool,
    pub default: bool,
}

/// What [`Registry::add`] did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Added {
    pub id: ToolchainId,
    /// Whether a toolchain of the same id was there before.
    pub updated: bool,
    /// Toolchains of other ids that had the same folder, now gone.
    pub replaced: Vec<ToolchainId>,
}

#[derive(Debug)]
pub struct Registry {
    store: Store,
}

fn to_json(toolchain: &Toolchain) -> Result<String> {
    serde_json::to_string(toolchain)
        .map_err(|error| Error::new("store.failed").with("reason", error.to_string()))
}

fn from_json(text: &str) -> Result<Toolchain> {
    serde_json::from_str(text)
        .map_err(|error| Error::new("store.failed").with("reason", error.to_string()))
}

/// The folder as compared between toolchains: resolved when it exists.
fn home_key(home: &Path) -> String {
    std::fs::canonicalize(home)
        .unwrap_or_else(|_| home.to_path_buf())
        .display()
        .to_string()
}

impl Registry {
    /// The registry in `store`, creating its tables the first time.
    pub fn new(store: Store) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self { store })
    }

    /// Opens (creating if needed) the database file at `path`.
    pub fn open(path: &Path) -> Result<Self> {
        Self::new(Store::open(path)?)
    }

    /// Every toolchain, or those of `kind`: by kind, newest version first, then by vendor.
    pub fn list(&self, kind: Option<&ToolchainKind>) -> Result<Vec<Entry>> {
        let (toolchains, defaults) = self.store.with(|connection| {
            let mut statement = connection
                .prepare("SELECT data FROM toolchains WHERE ?1 IS NULL OR kind = ?1")
                .map_err(|e| sql_error(&e))?;
            let rows = statement
                .query_map(params![kind.map(ToolchainKind::as_str)], |row| {
                    row.get::<_, String>(0)
                })
                .map_err(|e| sql_error(&e))?;
            let mut toolchains = Vec::new();
            for row in rows {
                toolchains.push(from_json(&row.map_err(|e| sql_error(&e))?)?);
            }
            let mut statement = connection
                .prepare("SELECT id FROM toolchain_defaults")
                .map_err(|e| sql_error(&e))?;
            let defaults = statement
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| sql_error(&e))?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|e| sql_error(&e))?;
            Ok((toolchains, defaults))
        })?;
        let mut entries: Vec<Entry> = toolchains
            .into_iter()
            .map(|toolchain| Entry {
                missing: !toolchain.home.is_dir(),
                default: defaults.iter().any(|id| id == toolchain.id.as_str()),
                toolchain,
            })
            .collect();
        entries.sort_by(|a, b| {
            let (a, b) = (&a.toolchain, &b.toolchain);
            a.kind
                .cmp(&b.kind)
                .then_with(|| b.version.cmp(&a.version))
                .then_with(|| a.vendor.cmp(&b.vendor))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(entries)
    }

    pub fn get(&self, id: &ToolchainId) -> Result<Option<Toolchain>> {
        let data = self.store.with(|connection| {
            connection
                .query_row(
                    "SELECT data FROM toolchains WHERE id = ?1",
                    params![id.as_str()],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(|e| sql_error(&e))
        })?;
        data.as_deref().map(from_json).transpose()
    }

    /// Records `toolchain` under the id its kind, vendor, version and architecture make, in
    /// place of any of its kind in the same folder. One of the same id in another folder is
    /// replaced only when that folder is gone; else the id says the folder, too. A default
    /// or a project's choice of a replaced toolchain moves to the new one.
    pub fn add(&self, mut toolchain: Toolchain) -> Result<Added> {
        if !toolchain.home.is_dir() {
            return Err(Error::new("toolchain.home-missing")
                .with("home", toolchain.home.display().to_string()));
        }
        toolchain.id = ToolchainId::of(
            &toolchain.kind,
            toolchain.vendor.as_deref(),
            &toolchain.version,
            toolchain.arch,
        );
        let home = home_key(&toolchain.home);
        let elsewhere = self
            .get(&toolchain.id)?
            .is_some_and(|other| other.home.is_dir() && home_key(&other.home) != home);
        if elsewhere {
            toolchain.id = toolchain.id.at(&home);
        }
        let data = to_json(&toolchain)?;
        let id = toolchain.id.clone();
        self.store.transaction(|tx| {
            let updated = tx
                .query_row(
                    "SELECT 1 FROM toolchains WHERE id = ?1",
                    params![id.as_str()],
                    |_| Ok(()),
                )
                .optional()
                .map_err(|e| sql_error(&e))?
                .is_some();
            let mut statement = tx
                .prepare("SELECT id FROM toolchains WHERE home = ?1 AND kind = ?2 AND id <> ?3")
                .map_err(|e| sql_error(&e))?;
            let others = statement
                .query_map(params![home, toolchain.kind.as_str(), id.as_str()], |row| {
                    row.get::<_, String>(0)
                })
                .map_err(|e| sql_error(&e))?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|e| sql_error(&e))?;
            drop(statement);
            let mut replaced = Vec::new();
            for other in others {
                tx.execute("DELETE FROM toolchains WHERE id = ?1", params![other])
                    .map_err(|e| sql_error(&e))?;
                for table in [
                    "toolchain_defaults",
                    "project_toolchains",
                    "project_choices",
                ] {
                    tx.execute(
                        &format!("UPDATE {table} SET id = ?2 WHERE id = ?1"),
                        params![other, id.as_str()],
                    )
                    .map_err(|e| sql_error(&e))?;
                }
                replaced.push(ToolchainId::parse(&other)?);
            }
            tx.execute(
                "INSERT INTO toolchains (id, kind, home, data) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (id) DO UPDATE SET home = excluded.home, data = excluded.data",
                params![id.as_str(), toolchain.kind.as_str(), home, data],
            )
            .map_err(|e| sql_error(&e))?;
            Ok(Added {
                id: id.clone(),
                updated,
                replaced,
            })
        })
    }

    /// Forgets a toolchain (its folder stays) and its being the default.
    pub fn remove(&self, id: &ToolchainId) -> Result<()> {
        let removed = self.store.transaction(|tx| {
            tx.execute(
                "DELETE FROM toolchain_defaults WHERE id = ?1",
                params![id.as_str()],
            )
            .map_err(|e| sql_error(&e))?;
            tx.execute("DELETE FROM toolchains WHERE id = ?1", params![id.as_str()])
                .map_err(|e| sql_error(&e))
        })?;
        if removed == 0 {
            return Err(unknown(id));
        }
        Ok(())
    }

    /// Makes `id` the default of its kind.
    pub fn set_default(&self, id: &ToolchainId) -> Result<()> {
        let toolchain = self.get(id)?.ok_or_else(|| unknown(id))?;
        self.store.with(|connection| {
            connection
                .execute(
                    "INSERT INTO toolchain_defaults (kind, id) VALUES (?1, ?2)
                     ON CONFLICT (kind) DO UPDATE SET id = excluded.id",
                    params![toolchain.kind.as_str(), id.as_str()],
                )
                .map_err(|e| sql_error(&e))
        })?;
        Ok(())
    }

    /// The default toolchain of `kind`, if one is set.
    pub fn default_of(&self, kind: &ToolchainKind) -> Result<Option<Toolchain>> {
        let id = self.store.with(|connection| {
            connection
                .query_row(
                    "SELECT id FROM toolchain_defaults WHERE kind = ?1",
                    params![kind.as_str()],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(|e| sql_error(&e))
        })?;
        match id {
            Some(id) => self.get(&ToolchainId::parse(&id)?),
            None => Ok(None),
        }
    }

    /// Gives `project` toolchain `id` for its kind.
    pub fn bind(&self, project: &str, id: &ToolchainId) -> Result<()> {
        let toolchain = self.get(id)?.ok_or_else(|| unknown(id))?;
        self.store.with(|connection| {
            connection
                .execute(
                    "INSERT INTO project_toolchains (project, kind, id) VALUES (?1, ?2, ?3)
                     ON CONFLICT (project, kind) DO UPDATE SET id = excluded.id",
                    params![project, toolchain.kind.as_str(), id.as_str()],
                )
                .map_err(|e| sql_error(&e))
        })?;
        Ok(())
    }

    /// Takes back what `project` was given of kinds other than `kinds`.
    pub fn keep_bound(&self, project: &str, kinds: &[ToolchainKind]) -> Result<()> {
        self.store.transaction(|tx| {
            let mut statement = tx
                .prepare("SELECT kind FROM project_toolchains WHERE project = ?1")
                .map_err(|e| sql_error(&e))?;
            let had = statement
                .query_map(params![project], |row| row.get::<_, String>(0))
                .map_err(|e| sql_error(&e))?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|e| sql_error(&e))?;
            drop(statement);
            for kind in had {
                if kinds.iter().all(|kept| kept.as_str() != kind) {
                    tx.execute(
                        "DELETE FROM project_toolchains WHERE project = ?1 AND kind = ?2",
                        params![project, kind],
                    )
                    .map_err(|e| sql_error(&e))?;
                }
            }
            Ok(())
        })
    }

    /// Makes `project` use toolchain `id` of `kind` whatever it asks for; none leaves it to
    /// what the project asks for again. `filed` is the version its file says for it now. Errors:
    /// `toolchain.unknown` (`id`).
    pub fn choose(
        &self,
        project: &str,
        kind: &ToolchainKind,
        id: Option<&ToolchainId>,
        filed: Option<&str>,
    ) -> Result<()> {
        if let Some(id) = id {
            let known = self.get(id)?.filter(|toolchain| toolchain.kind == *kind);
            known.ok_or_else(|| unknown(id))?;
        }
        self.store.with(|connection| {
            match id {
                Some(id) => connection.execute(
                    "INSERT INTO project_choices (project, kind, id, filed) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (project, kind) DO UPDATE SET id = excluded.id, filed = excluded.filed",
                    params![project, kind.as_str(), id.as_str(), filed],
                ),
                None => connection.execute(
                    "DELETE FROM project_choices WHERE project = ?1 AND kind = ?2",
                    params![project, kind.as_str()],
                ),
            }
            .map_err(|e| sql_error(&e))
        })?;
        Ok(())
    }

    /// The toolchain of `kind` last chosen for `project` on this computer, while it is there,
    /// and the version written to the project's file then (see [`crate::project::chosen`]).
    pub fn chosen(
        &self,
        project: &str,
        kind: &ToolchainKind,
    ) -> Result<Option<(Toolchain, Option<String>)>> {
        let row = self.store.with(|connection| {
            connection
                .query_row(
                    "SELECT id, filed FROM project_choices WHERE project = ?1 AND kind = ?2",
                    params![project, kind.as_str()],
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
                )
                .optional()
                .map_err(|e| sql_error(&e))
        })?;
        let Some((id, filed)) = row else {
            return Ok(None);
        };
        let toolchain = self.get(&ToolchainId::parse(&id)?)?;
        Ok(toolchain
            .filter(|toolchain| toolchain.home.is_dir())
            .map(|toolchain| (toolchain, filed)))
    }

    /// The toolchain of `kind` that `project` was given for what it asks for.
    pub fn given(&self, project: &str, kind: &ToolchainKind) -> Result<Option<Toolchain>> {
        let id = self.store.with(|connection| {
            connection
                .query_row(
                    "SELECT id FROM project_toolchains WHERE project = ?1 AND kind = ?2",
                    params![project, kind.as_str()],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(|e| sql_error(&e))
        })?;
        match id {
            Some(id) => self.get(&ToolchainId::parse(&id)?),
            None => Ok(None),
        }
    }

    /// The toolchain that best meets `requirement` on a machine of architecture `host`: the
    /// default of its kind when it qualifies, else the newest version, preferring builds for
    /// `host` over ones that run anywhere. Toolchains whose folder is gone never qualify.
    pub fn find(
        &self,
        requirement: &ToolchainRequirement,
        host: Arch,
    ) -> Result<Option<Toolchain>> {
        let candidates: Vec<Entry> = self
            .list(Some(&requirement.kind))?
            .into_iter()
            .filter(|entry| !entry.missing && requirement.accepts(&entry.toolchain, host))
            .collect();
        if let Some(entry) = candidates.iter().find(|entry| entry.default) {
            return Ok(Some(entry.toolchain.clone()));
        }
        Ok(candidates
            .into_iter()
            .map(|entry| entry.toolchain)
            .max_by(|a, b| {
                a.version
                    .cmp(&b.version)
                    .then_with(|| (a.arch == host).cmp(&(b.arch == host)))
                    .then_with(|| b.id.cmp(&a.id))
            }))
    }
}

fn unknown(id: &ToolchainId) -> Error {
    Error::new("toolchain.unknown").with("id", id.as_str())
}

#[cfg(test)]
#[path = "registry_test.rs"]
mod tests;
