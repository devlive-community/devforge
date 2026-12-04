//! Workspace trust.
//!
//! Opening a project can run code: build scripts, build tool extensions, annotation processors,
//! run configurations, VCS hooks. A project is therefore *trusted* only when its root, or a
//! parent directory, was trusted by the user or by managed policy. Untrusted projects run in
//! restricted mode: features that would execute project code check [`TrustState::is_trusted`]
//! (or call `ProjectHandle::require_trust`) and stay off. An explicit refusal is remembered so
//! the user is not asked again.

use std::collections::BTreeSet;
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use devforge_base::{Error, Result};
use devforge_ext::{MessageBus, Topic};
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};
use devforge_vfs::VfsPath;
use serde::{Deserialize, Serialize};

const NAMESPACE: &str = "trust";

const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE trust_decisions (
              path       TEXT PRIMARY KEY,
              trusted    INTEGER NOT NULL,
              decided_ms INTEGER NOT NULL
          );",
}];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrustSource {
    User,
    Policy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum TrustState {
    /// Trusted because `root` (the path itself or a parent) is trusted.
    Trusted { root: VfsPath, source: TrustSource },
    /// The user refused to trust this path.
    Untrusted,
    /// Never decided: ask the user, restricted mode until then.
    Unknown,
}

impl TrustState {
    pub fn is_trusted(&self) -> bool {
        matches!(self, Self::Trusted { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustChanged {
    pub path: VfsPath,
}

/// Published whenever a decision changes; listeners re-evaluate the projects below `path`.
pub const TRUST_CHANGED: Topic<TrustChanged> = Topic::new("platform.trustChanged");

/// Trust decisions, persisted in the application store, plus policy-provided roots.
pub struct TrustStore {
    store: Arc<Store>,
    bus: Arc<MessageBus>,
    policy: RwLock<BTreeSet<VfsPath>>,
}

impl std::fmt::Debug for TrustStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrustStore").finish_non_exhaustive()
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or_default()
}

impl TrustStore {
    pub fn new(store: Arc<Store>, bus: Arc<MessageBus>) -> Result<Self> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        Ok(Self {
            store,
            bus,
            policy: RwLock::new(BTreeSet::new()),
        })
    }

    /// Replaces the roots trusted by managed policy.
    pub fn set_policy_roots(&self, roots: impl IntoIterator<Item = VfsPath>) {
        *self.policy.write().unwrap_or_else(|p| p.into_inner()) = roots.into_iter().collect();
    }

    fn decisions(&self) -> Result<Vec<(VfsPath, bool)>> {
        let rows: Vec<(String, bool)> = self.store.with(|conn| {
            let mut statement = conn
                .prepare("SELECT path, trusted FROM trust_decisions")
                .map_err(|err| sql_error(&err))?;
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(|err| sql_error(&err))?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|err| sql_error(&err))
        })?;
        Ok(rows
            .into_iter()
            .filter_map(|(path, trusted)| Some((VfsPath::parse(&path).ok()?, trusted)))
            .collect())
    }

    /// The trust state of `path`: the nearest trusted ancestor wins, then an explicit refusal of
    /// the path itself.
    pub fn state_of(&self, path: &VfsPath) -> Result<TrustState> {
        let mut best: Option<(VfsPath, TrustSource)> = None;
        let mut consider = |root: &VfsPath, source: TrustSource| {
            let deeper = best
                .as_ref()
                .is_none_or(|(current, _)| root.path().len() > current.path().len());
            if path.starts_with(root) && deeper {
                best = Some((root.clone(), source));
            }
        };
        for root in self.policy.read().unwrap_or_else(|p| p.into_inner()).iter() {
            consider(root, TrustSource::Policy);
        }
        let decisions = self.decisions()?;
        for (root, trusted) in &decisions {
            if *trusted {
                consider(root, TrustSource::User);
            }
        }
        if let Some((root, source)) = best {
            return Ok(TrustState::Trusted { root, source });
        }
        let refused = decisions
            .iter()
            .any(|(root, trusted)| !trusted && root == path);
        Ok(if refused {
            TrustState::Untrusted
        } else {
            TrustState::Unknown
        })
    }

    fn decide(&self, path: &VfsPath, trusted: Option<bool>) -> Result<()> {
        self.store.with(|conn| {
            match trusted {
                Some(trusted) => conn.execute(
                    "INSERT INTO trust_decisions(path, trusted, decided_ms) VALUES (?1, ?2, ?3)
                     ON CONFLICT(path) DO UPDATE SET trusted = excluded.trusted,
                         decided_ms = excluded.decided_ms",
                    params![path.to_string(), trusted, now_ms()],
                ),
                None => conn.execute(
                    "DELETE FROM trust_decisions WHERE path = ?1",
                    params![path.to_string()],
                ),
            }
            .map(|_| ())
            .map_err(|err| sql_error(&err))
        })?;
        let _ = self
            .bus
            .publish(&TRUST_CHANGED, &TrustChanged { path: path.clone() });
        Ok(())
    }

    /// Trusts `path` and everything below it.
    pub fn trust(&self, path: &VfsPath) -> Result<()> {
        self.decide(path, Some(true))
    }

    /// Remembers that the user refused to trust `path`.
    pub fn refuse(&self, path: &VfsPath) -> Result<()> {
        self.decide(path, Some(false))
    }

    /// Forgets the decision for `path`. Policy roots cannot be revoked here.
    pub fn forget(&self, path: &VfsPath) -> Result<()> {
        if self
            .policy
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .contains(path)
        {
            return Err(Error::new("trust.policy-managed").with("path", path.to_string()));
        }
        self.decide(path, None)
    }

    /// Paths the user trusted, for the settings page.
    pub fn trusted_roots(&self) -> Result<Vec<VfsPath>> {
        let mut roots: Vec<_> = self
            .decisions()?
            .into_iter()
            .filter(|(_, trusted)| *trusted)
            .map(|(path, _)| path)
            .collect();
        roots.sort();
        Ok(roots)
    }
}

#[cfg(test)]
#[path = "trust_test.rs"]
mod tests;
