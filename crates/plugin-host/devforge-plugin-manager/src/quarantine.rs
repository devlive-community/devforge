//! Quarantine: a plugin that keeps failing is stopped and kept off until the user restores it.
//!
//! Runtimes report each failure of a plugin (a WASM trap or deadline, a lost process) with
//! [`PluginManager::report_failure`]. More than [`CrashPolicy::max_failures`] within
//! [`CrashPolicy::window`] quarantines the plugin. A process plugin whose supervisor gives up
//! restarting it is quarantined at once with [`PluginManager::quarantine`].
//!
//! Quarantining stops the plugin and every plugin that must stop with it. Plugins requiring it
//! cannot resolve while it is quarantined; contributors to its extension points are restarted
//! and wait for the points to return. The state change, with the failure as its problem, is
//! published on the bus so the UI can tell the user.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use devforge_base::{Error, PluginId, Result};

use super::{ChangeOutcome, PluginManager, lock, not_found};
use crate::dynamic::check_dynamic;
use crate::state::{PluginEvent, PluginState};

/// When repeated failures quarantine a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrashPolicy {
    pub window: Duration,
    /// Failures within `window` that are still tolerated.
    pub max_failures: u32,
}

impl Default for CrashPolicy {
    fn default() -> Self {
        Self {
            window: Duration::from_secs(60),
            max_failures: 5,
        }
    }
}

/// Failure times of one plugin within the policy window.
#[derive(Debug, Default, Clone)]
pub struct FailureWindow {
    times: VecDeque<Instant>,
}

impl FailureWindow {
    /// Records a failure at `at`; true when it exceeds the policy.
    pub fn record(&mut self, at: Instant, policy: &CrashPolicy) -> bool {
        while self
            .times
            .front()
            .is_some_and(|first| at.saturating_duration_since(*first) > policy.window)
        {
            self.times.pop_front();
        }
        self.times.push_back(at);
        self.times.len() > policy.max_failures as usize
    }

    /// Failures still within the window as of the last record.
    pub fn len(&self) -> usize {
        self.times.len()
    }

    pub fn is_empty(&self) -> bool {
        self.times.is_empty()
    }
}

impl PluginManager {
    /// Replaces the default crash policy.
    #[must_use]
    pub fn with_crash_policy(mut self, policy: CrashPolicy) -> Self {
        self.crash_policy = policy;
        self
    }

    /// Records a failure of `id`. When it is one too many, the plugin is quarantined and the
    /// outcome of that returned.
    pub fn report_failure(&self, id: &PluginId, problem: Error) -> Result<Option<ChangeOutcome>> {
        let exceeded = lock(&self.failures)
            .entry(id.clone())
            .or_default()
            .record(Instant::now(), &self.crash_policy);
        tracing::warn!(plugin = %id, code = problem.code(), exceeded, "plugin failure");
        if exceeded {
            let problem = Error::new("plugin.quarantine.repeated-failures")
                .with("plugin", id.as_str())
                .with("failures", self.crash_policy.max_failures + 1)
                .with("seconds", self.crash_policy.window.as_secs())
                .caused_by(problem);
            self.quarantine(id, problem).map(Some)
        } else {
            Ok(None)
        }
    }

    /// Stops `id` and keeps it off; `problem` says why. A plugin that does not unload
    /// cleanly ends `PendingRestart` instead, which also keeps it off until the next start.
    pub fn quarantine(&self, id: &PluginId, problem: Error) -> Result<ChangeOutcome> {
        let mut loaded = lock(&self.operation);
        let record = self.plugins.get(id).ok_or_else(|| not_found(id))?;
        if matches!(
            record.state,
            PluginState::Quarantined | PluginState::Disabled | PluginState::PendingRestart
        ) {
            return Ok(ChangeOutcome::Applied {
                cascade: Default::default(),
                failed: Vec::new(),
            });
        }
        // Stopping is not optional here, so a change that would need a restart still stops
        // what it can.
        let cascade = check_dynamic(&self.plugins, &self.extensions, id)?
            .cascade()
            .clone();
        let order = self.stop_order(id, &cascade);
        let was_running = self.running_of(&order);
        let (own, mut failed) = self.stop_all(&order, id);
        lock(&self.failures).remove(id);
        if let Some(leak) = own {
            self.sync_locked(&mut loaded);
            return Ok(ChangeOutcome::PendingRestart {
                problems: vec![leak, problem],
            });
        }
        self.plugins
            .transition(id, PluginEvent::Quarantine, Some(problem))?;
        if let Err(error) = self.remember(|list| list.set_quarantined(id, true)) {
            tracing::warn!(plugin = %id, %error, "could not remember the quarantine");
        }
        self.sync_locked(&mut loaded);
        failed.extend(self.restart(&order, &was_running, id));
        Ok(ChangeOutcome::Applied { cascade, failed })
    }

    /// Lets a quarantined plugin run again: it resolves at once and activates on its next
    /// trigger (or now, with a startup event). Errors starting plugins are returned.
    pub fn restore(&self, id: &PluginId) -> Result<Vec<Error>> {
        let mut loaded = lock(&self.operation);
        self.plugins.transition(id, PluginEvent::Restore, None)?;
        if let Err(error) = self.remember(|list| list.set_quarantined(id, false)) {
            tracing::warn!(plugin = %id, %error, "could not forget the quarantine");
        }
        lock(&self.failures).remove(id);
        self.sync_locked(&mut loaded);
        Ok(self.start_on_startup(&loaded))
    }
}

#[cfg(test)]
#[path = "quarantine_test.rs"]
mod tests;
