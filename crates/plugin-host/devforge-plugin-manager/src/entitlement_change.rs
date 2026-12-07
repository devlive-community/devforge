//! Applying a change of license while the IDE runs.

use std::collections::BTreeSet;
use std::sync::Arc;

use devforge_base::{Error, PluginId};

use super::{ChangeOutcome, PluginManager, lock};
use crate::dynamic::{DynamicCheck, check_dynamic};
use crate::entitlements::{EntitlementProvider, check_entitled};

impl PluginManager {
    /// Switches to `provider` and applies it: running plugins it no longer covers stop (with
    /// the plugins that require them, which restart when they still can), plugins it now
    /// covers resolve and, when they activate on startup, start. Nothing of the users' data or
    /// settings is touched. When a plugin that lost its entitlement cannot stop without a
    /// restart, nothing stops and the outcome is `RestartRequired`; the provider is in place
    /// either way, so the next start honours it.
    pub fn apply_entitlements(&self, provider: Arc<dyn EntitlementProvider>) -> ChangeOutcome {
        let mut loaded = lock(&self.operation);
        self.plugins.set_entitlements(Arc::clone(&provider));
        let lost: BTreeSet<PluginId> = self
            .running_ids()
            .into_iter()
            .filter(|id| {
                self.plugins.get(id).is_some_and(|record| {
                    check_entitled(&record.manifest, provider.as_ref()).is_err()
                })
            })
            .collect();
        let mut cascade = BTreeSet::new();
        let mut reasons: Vec<Error> = Vec::new();
        for plugin in &lost {
            match check_dynamic(&self.plugins, &self.extensions, plugin) {
                Ok(DynamicCheck::Dynamic { cascade: more }) => cascade.extend(more),
                Ok(DynamicCheck::RestartRequired { reasons: more, .. }) => reasons.extend(more),
                Err(error) => reasons.push(error),
            }
        }
        if !reasons.is_empty() {
            return ChangeOutcome::RestartRequired { reasons };
        }
        let mut failed = Vec::new();
        let mut stopped = BTreeSet::new();
        if let Some(first) = lost.first() {
            let mut others = cascade.clone();
            others.extend(lost.iter().cloned());
            others.remove(first);
            let order = self.stop_order(first, &others);
            let was_running = self.running_of(&order);
            let (own, more) = self.stop_all(&order, first);
            failed.extend(own);
            failed.extend(more);
            self.sync_locked(&mut loaded);
            // Plugins that lost their entitlement no longer resolve, so only the cascade of
            // still-covered plugins starts again.
            failed.extend(self.restart(&order, &was_running, first));
            stopped = order.into_iter().collect();
        } else {
            self.sync_locked(&mut loaded);
        }
        failed.extend(self.start_on_startup(&loaded));
        stopped.extend(cascade);
        ChangeOutcome::Applied {
            cascade: stopped,
            failed,
        }
    }
}

#[cfg(test)]
#[path = "entitlement_change_test.rs"]
mod tests;
