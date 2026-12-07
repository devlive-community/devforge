//! Enabling and disabling plugins, with the cascade they cause.
//!
//! Disabling a plugin also disables every enabled plugin that requires it, directly or not;
//! plugins that only optionally depend on it keep running without the features it adds.
//! Enabling a plugin also enables the disabled plugins it requires. The choice is saved in
//! the [`DisabledList`] first, so a change that needs a restart still takes effect at the next
//! start.

use std::collections::BTreeSet;

use devforge_base::{Error, PluginId, Result};

use super::{ChangeOutcome, PluginManager, lock, not_found};
use crate::disabled::DisabledList;
use crate::dynamic::{DynamicCheck, check_dynamic, check_dynamic_manifest};
use crate::registry::PluginRecord;
use crate::state::{PluginEvent, PluginState};

/// What disabling a plugin would do to the others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisableImpact {
    /// Enabled plugins that require it, directly or through each other: disabled with it.
    pub required_by: BTreeSet<PluginId>,
    /// Plugins left enabled that optionally depend on it (or on a plugin disabled with it)
    /// and lose the features it adds.
    pub optional_for: BTreeSet<PluginId>,
}

fn is_off(state: PluginState) -> bool {
    state == PluginState::Disabled
}

/// Plugins disabled with `id`, and plugins that keep running with less.
fn impact(records: &[PluginRecord], id: &PluginId) -> DisableImpact {
    let mut off = BTreeSet::from([id.clone()]);
    loop {
        let next: Vec<PluginId> = records
            .iter()
            .filter(|record| !is_off(record.state) && !off.contains(record.id()))
            .filter(|record| {
                record
                    .manifest
                    .dependencies
                    .keys()
                    .any(|dependency| off.contains(dependency))
            })
            .map(|record| record.id().clone())
            .collect();
        if next.is_empty() {
            break;
        }
        off.extend(next);
    }
    let optional_for = records
        .iter()
        .filter(|record| !is_off(record.state) && !off.contains(record.id()))
        .filter(|record| {
            record
                .manifest
                .optional_dependencies
                .keys()
                .any(|dependency| off.contains(dependency))
        })
        .map(|record| record.id().clone())
        .collect();
    off.remove(id);
    DisableImpact {
        required_by: off,
        optional_for,
    }
}

/// Disabled plugins `id` requires, directly or through each other.
fn requirements(records: &[PluginRecord], id: &PluginId) -> BTreeSet<PluginId> {
    let find = |plugin: &PluginId| records.iter().find(|record| record.id() == plugin);
    let mut needed = BTreeSet::new();
    let mut queue = vec![id.clone()];
    while let Some(plugin) = queue.pop() {
        let Some(record) = find(&plugin) else {
            continue;
        };
        for dependency in record.manifest.dependencies.keys() {
            if find(dependency).is_some_and(|dep| is_off(dep.state))
                && needed.insert(dependency.clone())
            {
                queue.push(dependency.clone());
            }
        }
    }
    needed.remove(id);
    needed
}

impl PluginManager {
    /// Keeps the disabled and quarantined plugins in `list`, saving every change.
    #[must_use]
    pub fn with_disabled_list(mut self, list: DisabledList) -> Self {
        self.disabled = Some(std::sync::Mutex::new(list));
        self
    }

    /// Applies `change` to the disabled list, if there is one, and saves it when it changed.
    pub(super) fn remember(&self, change: impl FnOnce(&mut DisabledList) -> bool) -> Result<()> {
        let Some(list) = &self.disabled else {
            return Ok(());
        };
        let mut list = lock(list);
        let before = list.clone();
        if change(&mut list)
            && let Err(error) = list.save()
        {
            *list = before;
            return Err(error);
        }
        Ok(())
    }

    /// What disabling `id` would do.
    pub fn disable_impact(&self, id: &PluginId) -> Result<DisableImpact> {
        let records = self.plugins.list();
        if !records.iter().any(|record| record.id() == id) {
            return Err(not_found(id));
        }
        Ok(impact(&records, id))
    }

    /// The disabled plugins that enabling `id` enables with it.
    pub fn enable_requirements(&self, id: &PluginId) -> Result<BTreeSet<PluginId>> {
        let records = self.plugins.list();
        if !records.iter().any(|record| record.id() == id) {
            return Err(not_found(id));
        }
        Ok(requirements(&records, id))
    }

    /// Disables `id` and the plugins that require it. `cascade` in the outcome lists every
    /// other plugin stopped, disabled or restarted.
    pub fn disable(&self, id: &PluginId) -> Result<ChangeOutcome> {
        let mut loaded = lock(&self.operation);
        let record = self.plugins.get(id).ok_or_else(|| not_found(id))?;
        if is_off(record.state) {
            return Ok(ChangeOutcome::Applied {
                cascade: BTreeSet::new(),
                failed: Vec::new(),
            });
        }
        let set: BTreeSet<PluginId> = std::iter::once(id.clone())
            .chain(impact(&self.plugins.list(), id).required_by)
            .collect();
        let mut reasons = Vec::new();
        let mut cascade = BTreeSet::new();
        for plugin in &set {
            match check_dynamic(&self.plugins, &self.extensions, plugin)? {
                DynamicCheck::Dynamic { cascade: more } => cascade.extend(more),
                DynamicCheck::RestartRequired { reasons: more, .. } => reasons.extend(more),
            }
        }
        self.remember(|list| {
            set.iter().fold(false, |changed, plugin| {
                list.set_disabled(plugin, true) | changed
            })
        })?;
        if !reasons.is_empty() {
            return Ok(ChangeOutcome::RestartRequired { reasons });
        }
        cascade.extend(set.iter().cloned());
        cascade.remove(id);
        let order = self.stop_order(id, &cascade);
        let was_running = self.running_of(&order);
        let (own, mut failed) = self.stop_all(&order, id);
        if let Some(leak) = own {
            self.sync_locked(&mut loaded);
            return Ok(ChangeOutcome::PendingRestart {
                problems: vec![leak],
            });
        }
        for plugin in &set {
            // A plugin left pending by a leak is already off until the next start.
            if self.plugins.state(plugin) != Some(PluginState::PendingRestart) {
                self.plugins
                    .transition(plugin, PluginEvent::Disable, None)?;
            }
        }
        self.sync_locked(&mut loaded);
        failed.extend(self.restart(&order, &was_running, id));
        Ok(ChangeOutcome::Applied { cascade, failed })
    }

    /// Enables `id` and the disabled plugins it requires. They resolve at once and activate
    /// on their next trigger (startup plugins now); errors starting them are in `failed`.
    pub fn enable(&self, id: &PluginId) -> Result<ChangeOutcome> {
        let mut loaded = lock(&self.operation);
        let record = self.plugins.get(id).ok_or_else(|| not_found(id))?;
        let mut set = requirements(&self.plugins.list(), id);
        if is_off(record.state) {
            set.insert(id.clone());
        }
        let mut reasons: Vec<Error> = Vec::new();
        for plugin in &set {
            if let Some(record) = self.plugins.get(plugin)
                && let DynamicCheck::RestartRequired { reasons: more, .. } =
                    check_dynamic_manifest(&self.plugins, &self.extensions, &record.manifest)
            {
                reasons.extend(more);
            }
        }
        self.remember(|list| {
            set.iter()
                .fold(list.set_disabled(id, false), |changed, plugin| {
                    list.set_disabled(plugin, false) | changed
                })
        })?;
        if !reasons.is_empty() {
            return Ok(ChangeOutcome::RestartRequired { reasons });
        }
        for plugin in &set {
            self.plugins.transition(plugin, PluginEvent::Enable, None)?;
        }
        self.sync_locked(&mut loaded);
        let failed = self.start_on_startup(&loaded);
        set.remove(id);
        Ok(ChangeOutcome::Applied {
            cascade: set,
            failed,
        })
    }
}

#[cfg(test)]
#[path = "toggle_test.rs"]
mod tests;
