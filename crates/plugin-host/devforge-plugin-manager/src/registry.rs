//! The plugin registry: every known plugin with its manifest, origin, install reasons and
//! state. Resolution against the running platform decides which plugins may contribute.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use devforge_base::{Error, PluginId, Result};
use devforge_ext::{MessageBus, Topic};
use devforge_plugin_manifest::{Manifest, Severity, validate};
use devforge_plugin_resolver::{Candidate, Environment, Request, Universe, resolve};
use semver::{Comparator, Op, VersionReq};
use serde::{Deserialize, Serialize};

use crate::entitlements::{CommunityEntitlements, EntitlementProvider, check_entitled};
use crate::state::{PluginEvent, PluginState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// Shipped with the IDE.
    Bundled,
    /// Installed by the user or a policy.
    User,
}

/// Why a plugin is installed; a plugin may have several reasons at once.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "by")]
pub enum InstallReason {
    /// The user or a policy asked for it.
    Explicit,
    /// A member of this pack.
    Pack(PluginId),
    /// Required by this plugin.
    Dependency(PluginId),
}

impl InstallReason {
    /// The plugin the reason depends on, if any.
    pub fn by(&self) -> Option<&PluginId> {
        match self {
            Self::Explicit => None,
            Self::Pack(id) | Self::Dependency(id) => Some(id),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PluginRecord {
    pub manifest: Arc<Manifest>,
    /// Unpacked plugin directory.
    pub location: PathBuf,
    pub origin: Origin,
    pub reasons: BTreeSet<InstallReason>,
    pub state: PluginState,
    pub pinned: bool,
    /// Why the plugin is in `ResolveFailed`, `PendingRestart` or `Quarantined`.
    pub problem: Option<Error>,
}

impl PluginRecord {
    pub fn id(&self) -> &PluginId {
        self.manifest.id()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginStateChanged {
    pub id: PluginId,
    pub from: PluginState,
    pub to: PluginState,
}

pub const PLUGIN_STATE_CHANGED: Topic<PluginStateChanged> = Topic::new("plugins.stateChanged");

pub struct PluginRegistry {
    bus: Arc<MessageBus>,
    environment: Environment,
    plugins: RwLock<BTreeMap<PluginId, PluginRecord>>,
    entitlements: RwLock<Arc<dyn EntitlementProvider>>,
}

impl std::fmt::Debug for PluginRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginRegistry")
            .field("plugins", &self.read().keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl PluginRegistry {
    pub fn new(bus: Arc<MessageBus>, environment: Environment) -> Self {
        Self {
            bus,
            environment,
            plugins: RwLock::new(BTreeMap::new()),
            entitlements: RwLock::new(Arc::new(CommunityEntitlements)),
        }
    }

    /// What the current license grants. [`CommunityEntitlements`] until replaced.
    pub fn entitlements(&self) -> Arc<dyn EntitlementProvider> {
        Arc::clone(&self.entitlements.read().unwrap_or_else(|p| p.into_inner()))
    }

    /// Replaces the provider. Takes effect at the next resolution; use
    /// [`PluginManager::apply_entitlements`](crate::PluginManager::apply_entitlements) to
    /// unload and load plugins at once.
    pub fn set_entitlements(&self, provider: Arc<dyn EntitlementProvider>) {
        *self.entitlements.write().unwrap_or_else(|p| p.into_inner()) = provider;
    }

    fn read(&self) -> RwLockReadGuard<'_, BTreeMap<PluginId, PluginRecord>> {
        self.plugins.read().unwrap_or_else(|p| p.into_inner())
    }

    fn write(&self) -> RwLockWriteGuard<'_, BTreeMap<PluginId, PluginRecord>> {
        self.plugins.write().unwrap_or_else(|p| p.into_inner())
    }

    pub fn environment(&self) -> &Environment {
        &self.environment
    }

    /// Registers an unpacked plugin in `Installed` (or `Disabled`). A manifest with validation
    /// errors is refused with `plugin.manifest.invalid`, the first error as cause.
    pub fn register(
        &self,
        manifest: Manifest,
        location: PathBuf,
        origin: Origin,
        reasons: BTreeSet<InstallReason>,
        disabled: bool,
    ) -> Result<()> {
        if let Some(problem) = validate(&manifest)
            .into_iter()
            .find(|d| d.severity == Severity::Error)
        {
            return Err(Error::new("plugin.manifest.invalid")
                .with("plugin", manifest.id().as_str())
                .caused_by(problem.problem));
        }
        let id = manifest.id().clone();
        let mut plugins = self.write();
        if plugins.contains_key(&id) {
            return Err(Error::new("plugin.already-registered").with("plugin", id.as_str()));
        }
        let state = if disabled {
            PluginState::Disabled
        } else {
            PluginState::Installed
        };
        plugins.insert(
            id,
            PluginRecord {
                manifest: Arc::new(manifest),
                location,
                origin,
                reasons,
                state,
                pinned: false,
                problem: None,
            },
        );
        Ok(())
    }

    /// Removes a plugin that is not active. Returns its record.
    pub fn unregister(&self, id: &PluginId) -> Result<PluginRecord> {
        let mut plugins = self.write();
        match plugins.get(id) {
            None => Err(not_found(id)),
            Some(record) if record.state == PluginState::Active => {
                Err(Error::new("plugin.still-active").with("plugin", id.as_str()))
            }
            Some(_) => Ok(plugins.remove(id).expect("checked above")),
        }
    }

    pub fn get(&self, id: &PluginId) -> Option<PluginRecord> {
        self.read().get(id).cloned()
    }

    pub fn state(&self, id: &PluginId) -> Option<PluginState> {
        self.read().get(id).map(|record| record.state)
    }

    pub fn list(&self) -> Vec<PluginRecord> {
        self.read().values().cloned().collect()
    }

    /// Plugins whose declarative contributions are live.
    pub fn contributing(&self) -> Vec<PluginRecord> {
        self.read()
            .values()
            .filter(|record| record.state.contributes())
            .cloned()
            .collect()
    }

    /// Adds an install reason. Returns whether it was new.
    pub fn add_reason(&self, id: &PluginId, reason: InstallReason) -> Result<bool> {
        let mut plugins = self.write();
        let record = plugins.get_mut(id).ok_or_else(|| not_found(id))?;
        Ok(record.reasons.insert(reason))
    }

    /// Removes an install reason. Returns whether it was there.
    pub fn remove_reason(&self, id: &PluginId, reason: &InstallReason) -> Result<bool> {
        let mut plugins = self.write();
        let record = plugins.get_mut(id).ok_or_else(|| not_found(id))?;
        Ok(record.reasons.remove(reason))
    }

    pub fn set_pinned(&self, id: &PluginId, pinned: bool) -> Result<()> {
        let mut plugins = self.write();
        plugins.get_mut(id).ok_or_else(|| not_found(id))?.pinned = pinned;
        Ok(())
    }

    /// Applies `event` to a plugin and announces the change.
    pub fn transition(
        &self,
        id: &PluginId,
        event: PluginEvent,
        problem: Option<Error>,
    ) -> Result<PluginState> {
        let change = {
            let mut plugins = self.write();
            let record = plugins.get_mut(id).ok_or_else(|| not_found(id))?;
            let from = record.state;
            let to = from.apply(event)?;
            record.state = to;
            record.problem = match to {
                PluginState::ResolveFailed
                | PluginState::PendingRestart
                | PluginState::Quarantined => problem,
                _ => None,
            };
            (from != to).then(|| PluginStateChanged {
                id: id.clone(),
                from,
                to,
            })
        };
        if let Some(change) = &change {
            let _ = self.bus.publish(&PLUGIN_STATE_CHANGED, change);
        }
        Ok(change.map_or_else(
            || self.state(id).unwrap_or(PluginState::Installed),
            |c| c.to,
        ))
    }

    /// Checks every enabled plugin that is not running against the others and the platform:
    /// each moves to `Resolved` or `ResolveFailed` (with the conflict as its problem). Active,
    /// disabled, quarantined and pending plugins are left alone but still count as present
    /// when they are active. A plugin the license does not cover fails with
    /// `plugin.entitlement.missing`.
    pub fn resolve_all(&self) {
        let records = self.list();
        let present: Vec<&PluginRecord> = records
            .iter()
            .filter(|r| {
                matches!(
                    r.state,
                    PluginState::Installed
                        | PluginState::Resolved
                        | PluginState::ResolveFailed
                        | PluginState::Active
                        | PluginState::Unloaded
                )
            })
            .collect();
        // A plugin the license does not cover is not there for the others either, so its
        // dependents fail to resolve with it. Running plugins stay until the manager stops them.
        let provider = self.entitlements();
        let mut unentitled = Vec::new();
        let present: Vec<&PluginRecord> = present
            .into_iter()
            .filter(|record| {
                if record.state == PluginState::Active {
                    return true;
                }
                match check_entitled(&record.manifest, provider.as_ref()) {
                    Ok(()) => true,
                    Err(problem) => {
                        unentitled.push((record.id().clone(), problem));
                        false
                    }
                }
            })
            .collect();
        for (id, problem) in unentitled {
            let _ = self.transition(&id, PluginEvent::ResolveFailed, Some(problem));
        }
        let mut universe = Universe::new();
        for record in &present {
            universe.add(Candidate::from_manifest(&record.manifest));
        }
        let installed = present
            .iter()
            .map(|r| (r.id().clone(), r.manifest.plugin.version.clone()))
            .collect();
        for record in &present {
            if record.state == PluginState::Active {
                continue;
            }
            let request = Request {
                roots: vec![(
                    record.id().clone(),
                    exactly(&record.manifest.plugin.version),
                )],
                installed: BTreeMap::clone(&installed),
                ..Request::default()
            };
            let outcome = resolve(&universe, &self.environment, &request);
            let (event, problem) = match outcome {
                Ok(_) => (PluginEvent::Resolved, None),
                Err(error) => (PluginEvent::ResolveFailed, Some(Error::from(error))),
            };
            let _ = self.transition(record.id(), event, problem);
        }
    }
}

fn exactly(version: &semver::Version) -> VersionReq {
    VersionReq {
        comparators: vec![Comparator {
            op: Op::Exact,
            major: version.major,
            minor: Some(version.minor),
            patch: Some(version.patch),
            pre: version.pre.clone(),
        }],
    }
}

fn not_found(id: &PluginId) -> Error {
    Error::new("plugin.not-found").with("plugin", id.as_str())
}

#[cfg(test)]
#[path = "registry_test.rs"]
mod tests;
