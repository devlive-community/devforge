//! Plugin packs and install reasons.
//!
//! A pack has no code; it names its members. Installing a pack installs the members it needs
//! (packs inside packs too) with the reason `Pack(<pack>)`, or adds that reason to members
//! that are already there, all or nothing. Removing a plugin also removes the plugins that were
//! only there for it: members and dependencies whose every reason points at a plugin being
//! removed and that nothing left requires. Plugins the user installed explicitly, and bundled
//! ones, always stay.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use devforge_base::{Error, PluginId, Result};
use devforge_plugin_manifest::{Manifest, PackMember};
use devforge_plugin_resolver::Candidate;

use super::{ChangeOutcome, PluginManager, not_found};
use crate::dynamic::{DynamicCheck, check_dynamic};
use crate::registry::{InstallReason, Origin, PluginRecord};

/// What a new version of a pack changes in its member list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackChanges {
    /// Members the new version adds.
    pub added: Vec<PackMember>,
    /// Members the new version drops; they lose the pack as an install reason.
    pub removed: Vec<PluginId>,
}

fn members(manifest: &Manifest) -> &[PackMember] {
    manifest
        .pack
        .as_ref()
        .map_or(&[], |pack| pack.members.as_slice())
}

/// Compares the member lists of two versions of a pack.
pub fn pack_changes(old: &Manifest, new: &Manifest) -> PackChanges {
    let before: BTreeSet<&PluginId> = members(old).iter().map(|m| &m.id).collect();
    let after: BTreeSet<&PluginId> = members(new).iter().map(|m| &m.id).collect();
    PackChanges {
        added: members(new)
            .iter()
            .filter(|m| !before.contains(&m.id))
            .cloned()
            .collect(),
        removed: members(old)
            .iter()
            .filter(|m| !after.contains(&m.id))
            .map(|m| m.id.clone())
            .collect(),
    }
}

fn requires(record: &PluginRecord, id: &PluginId) -> bool {
    Candidate::from_manifest(&record.manifest)
        .dependencies
        .contains_key(id)
}

/// Whether nothing keeps `record` once the plugins in `gone` are removed: it was installed by
/// the user's side (not bundled), it is not explicit, every reason points at a plugin in `gone`
/// or no longer installed, and no other plugin left requires it.
fn unwanted(
    record: &PluginRecord,
    gone: &BTreeSet<PluginId>,
    records: &BTreeMap<PluginId, PluginRecord>,
) -> bool {
    record.origin == Origin::User
        && record.reasons.iter().all(|reason| {
            reason
                .by()
                .is_some_and(|by| gone.contains(by) || !records.contains_key(by))
        })
        && !records.values().any(|other| {
            other.id() != record.id() && !gone.contains(other.id()) && requires(other, record.id())
        })
}

/// Pending changes of a pack operation, undone when it fails.
#[derive(Default)]
struct Transaction {
    installed: Vec<PluginId>,
    reasons: Vec<(PluginId, InstallReason)>,
    failed: Vec<Error>,
}

/// How a pack operation stopped short.
enum Stop {
    Restart(Vec<Error>),
    Failed(Error),
}

impl From<Error> for Stop {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

fn member_error(code: &'static str, pack: &PluginId, member: &PluginId) -> Error {
    Error::new(code)
        .with("pack", pack.as_str())
        .with("member", member.as_str())
}

fn check_version(pack: &PluginId, member: &PackMember, manifest: &Manifest) -> Result<()> {
    if member.version.matches(&manifest.plugin.version) {
        Ok(())
    } else {
        Err(member_error("plugin.pack.member-version", pack, &member.id)
            .with("required", member.version.to_string())
            .with("version", manifest.plugin.version.to_string()))
    }
}

impl PluginManager {
    /// Installs `pack` from `location` with its members, which are taken from `available` when
    /// they are not installed yet. Optional members in `skip` are left out. Members already
    /// installed get the pack as another install reason. Either everything is installed or,
    /// on failure or when anything needs a restart, nothing changes.
    pub fn install_pack(
        &self,
        pack: Manifest,
        location: PathBuf,
        available: Vec<(Manifest, PathBuf)>,
        skip: &BTreeSet<PluginId>,
        origin: Origin,
        reason: InstallReason,
    ) -> Result<ChangeOutcome> {
        let id = pack.id().clone();
        if !pack.is_pack() {
            return Err(Error::new("plugin.pack.not-a-pack").with("plugin", id.as_str()));
        }
        if self.plugins.get(&id).is_some() {
            return Err(Error::new("plugin.already-registered").with("plugin", id.as_str()));
        }
        let mut available: BTreeMap<PluginId, (Manifest, PathBuf)> = available
            .into_iter()
            .map(|(manifest, location)| (manifest.id().clone(), (manifest, location)))
            .collect();
        let mut tx = Transaction::default();
        let result = self.add_pack(
            pack,
            location,
            &mut available,
            skip,
            origin,
            reason,
            &mut tx,
        );
        self.finish(&id, result, tx)
    }

    /// Updates an installed pack to `pack` from `location`. Added members are installed from
    /// `available` (optional ones in `skip` are left out); dropped members lose the pack as an
    /// install reason and show up in [`PluginManager::orphans`] when nothing else keeps them.
    pub fn update_pack(
        &self,
        pack: Manifest,
        location: PathBuf,
        available: Vec<(Manifest, PathBuf)>,
        skip: &BTreeSet<PluginId>,
    ) -> Result<ChangeOutcome> {
        let id = pack.id().clone();
        let old = self.plugins.get(&id).ok_or_else(|| not_found(&id))?;
        if !old.manifest.is_pack() || !pack.is_pack() {
            return Err(Error::new("plugin.pack.not-a-pack").with("plugin", id.as_str()));
        }
        let changes = pack_changes(&old.manifest, &pack);
        let mut available: BTreeMap<PluginId, (Manifest, PathBuf)> = available
            .into_iter()
            .map(|(manifest, location)| (manifest.id().clone(), (manifest, location)))
            .collect();
        let mut tx = Transaction::default();
        let mut result = Ok(());
        for member in &changes.added {
            result = self.add_member(&id, member, &mut available, skip, old.origin, &mut tx);
            if result.is_err() {
                break;
            }
        }
        if result.is_ok() {
            result = match self.update(pack, location) {
                Ok(ChangeOutcome::Applied { failed, .. }) => {
                    tx.failed.extend(failed);
                    Ok(())
                }
                Ok(ChangeOutcome::RestartRequired { reasons }) => Err(Stop::Restart(reasons)),
                Ok(ChangeOutcome::PendingRestart { problems }) => Err(Stop::Failed(
                    problems
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| Error::new("plugin.update.failed")),
                )),
                Err(error) => Err(Stop::Failed(error)),
            };
        }
        if result.is_ok() {
            let dropped = InstallReason::Pack(id.clone());
            for member in &changes.removed {
                let _ = self.plugins.remove_reason(member, &dropped);
            }
        }
        self.finish(&id, result, tx)
    }

    fn finish(
        &self,
        pack: &PluginId,
        result: std::result::Result<(), Stop>,
        tx: Transaction,
    ) -> Result<ChangeOutcome> {
        match result {
            Ok(()) => Ok(ChangeOutcome::Applied {
                cascade: tx.installed.into_iter().collect(),
                failed: tx.failed,
            }),
            Err(stop) => {
                self.undo(tx);
                match stop {
                    Stop::Restart(reasons) => Ok(ChangeOutcome::RestartRequired { reasons }),
                    Stop::Failed(error) => Err(Error::new("plugin.pack.install-failed")
                        .with("pack", pack.as_str())
                        .caused_by(error)),
                }
            }
        }
    }

    fn undo(&self, tx: Transaction) {
        for id in tx.installed.iter().rev() {
            if let Err(error) = self.uninstall(id) {
                tracing::warn!(plugin = %id, code = error.code(), "could not undo a pack member");
            }
        }
        for (id, reason) in &tx.reasons {
            let _ = self.plugins.remove_reason(id, reason);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_pack(
        &self,
        pack: Manifest,
        location: PathBuf,
        available: &mut BTreeMap<PluginId, (Manifest, PathBuf)>,
        skip: &BTreeSet<PluginId>,
        origin: Origin,
        reason: InstallReason,
        tx: &mut Transaction,
    ) -> std::result::Result<(), Stop> {
        let id = pack.id().clone();
        for member in members(&pack) {
            self.add_member(&id, member, available, skip, origin, tx)?;
        }
        self.add_plugin(pack, location, origin, reason, tx)
    }

    fn add_member(
        &self,
        pack: &PluginId,
        member: &PackMember,
        available: &mut BTreeMap<PluginId, (Manifest, PathBuf)>,
        skip: &BTreeSet<PluginId>,
        origin: Origin,
        tx: &mut Transaction,
    ) -> std::result::Result<(), Stop> {
        if skip.contains(&member.id) {
            if member.optional {
                return Ok(());
            }
            return Err(member_error("plugin.pack.member-required", pack, &member.id).into());
        }
        let reason = InstallReason::Pack(pack.clone());
        if let Some(record) = self.plugins.get(&member.id) {
            check_version(pack, member, &record.manifest)?;
            if self.plugins.add_reason(&member.id, reason.clone())? {
                tx.reasons.push((member.id.clone(), reason));
            }
            return Ok(());
        }
        let (manifest, location) = available
            .remove(&member.id)
            .ok_or_else(|| member_error("plugin.pack.member-missing", pack, &member.id))?;
        check_version(pack, member, &manifest)?;
        if manifest.is_pack() {
            self.add_pack(manifest, location, available, skip, origin, reason, tx)
        } else {
            self.add_plugin(manifest, location, origin, reason, tx)
        }
    }

    fn add_plugin(
        &self,
        manifest: Manifest,
        location: PathBuf,
        origin: Origin,
        reason: InstallReason,
        tx: &mut Transaction,
    ) -> std::result::Result<(), Stop> {
        let id = manifest.id().clone();
        match self.install(manifest, location, origin, BTreeSet::from([reason]))? {
            ChangeOutcome::Applied { failed, .. } => {
                tx.installed.push(id);
                tx.failed.extend(failed);
                Ok(())
            }
            ChangeOutcome::RestartRequired { reasons } => Err(Stop::Restart(reasons)),
            ChangeOutcome::PendingRestart { problems } => Err(Stop::Failed(
                problems
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| Error::new("plugin.install.failed")),
            )),
        }
    }

    /// What removing `id` removes: `id` first, then the plugins that were only there for it
    /// (or for each other) and that nothing left requires, in the order to uninstall them.
    pub fn removal_plan(&self, id: &PluginId) -> Result<Vec<PluginId>> {
        let records: BTreeMap<PluginId, PluginRecord> = self
            .plugins
            .list()
            .into_iter()
            .map(|record| (record.id().clone(), record))
            .collect();
        if !records.contains_key(id) {
            return Err(not_found(id));
        }
        let mut plan = vec![id.clone()];
        let mut gone = BTreeSet::from([id.clone()]);
        while let Some(next) = records.values().find(|record| {
            !gone.contains(record.id())
                && !record.reasons.is_empty()
                && unwanted(record, &gone, &records)
        }) {
            plan.push(next.id().clone());
            gone.insert(next.id().clone());
        }
        Ok(plan)
    }

    /// Plugins nothing keeps any more, e.g. members a pack update dropped: no reason left, or
    /// only reasons pointing at plugins that are gone, and nothing requires them. They are
    /// offered for removal, never removed on their own.
    pub fn orphans(&self) -> Vec<PluginId> {
        let records: BTreeMap<PluginId, PluginRecord> = self
            .plugins
            .list()
            .into_iter()
            .map(|record| (record.id().clone(), record))
            .collect();
        let none = BTreeSet::new();
        records
            .values()
            .filter(|record| unwanted(record, &none, &records))
            .map(|record| record.id().clone())
            .collect()
    }

    /// Uninstalls `id` and the rest of its [`removal_plan`](Self::removal_plan). Survivors
    /// lose the install reasons that pointed at removed plugins. When any of them needs a
    /// restart, nothing changes.
    pub fn uninstall_with_orphans(&self, id: &PluginId) -> Result<ChangeOutcome> {
        let plan = self.removal_plan(id)?;
        let mut reasons = Vec::new();
        for plugin in &plan {
            if let DynamicCheck::RestartRequired { reasons: more, .. } =
                check_dynamic(&self.plugins, &self.extensions, plugin)?
            {
                reasons.extend(more);
            }
        }
        if !reasons.is_empty() {
            return Ok(ChangeOutcome::RestartRequired { reasons });
        }
        let mut removed = BTreeSet::new();
        let mut failed = Vec::new();
        for plugin in &plan {
            match self.uninstall(plugin)? {
                ChangeOutcome::Applied { failed: more, .. } => {
                    removed.insert(plugin.clone());
                    failed.extend(more);
                }
                other if plugin == id => return Ok(other),
                ChangeOutcome::RestartRequired { reasons: problems }
                | ChangeOutcome::PendingRestart { problems } => failed.extend(problems),
            }
        }
        for record in self.plugins.list() {
            for reason in &record.reasons {
                if reason.by().is_some_and(|by| removed.contains(by)) {
                    let _ = self.plugins.remove_reason(record.id(), reason);
                }
            }
        }
        removed.remove(id);
        Ok(ChangeOutcome::Applied {
            cascade: removed,
            failed,
        })
    }
}

#[cfg(test)]
#[path = "packs_test.rs"]
mod tests;
