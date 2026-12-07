//! The lifecycle state machine. Every state change goes through [`PluginState::apply`], so an
//! impossible transition is an error instead of a silently inconsistent plugin.

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginState {
    /// Unpacked and registered; dependencies not checked yet.
    Installed,
    /// Dependencies, platform and API versions are satisfied.
    Resolved,
    /// Something it needs is missing or conflicting.
    ResolveFailed,
    /// Code instantiated (declarative contributions are live from `Resolved` on).
    Active,
    /// Was active and has been unloaded without a restart.
    Unloaded,
    Disabled,
    /// A change was staged that takes effect at the next start.
    PendingRestart,
    /// Crashed too often; stays off until the user restores it.
    Quarantined,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PluginEvent {
    Resolved,
    ResolveFailed,
    Activate,
    Unload,
    Disable,
    Enable,
    RequireRestart,
    Quarantine,
    /// The user restored a quarantined plugin.
    Restore,
}

impl PluginState {
    /// Whether declarative contributions of a plugin in this state are visible.
    pub fn contributes(self) -> bool {
        matches!(self, Self::Resolved | Self::Active | Self::Unloaded)
    }

    /// The state after `event`, or `plugin.state.invalid-transition`.
    pub fn apply(self, event: PluginEvent) -> Result<Self> {
        use PluginEvent as E;
        use PluginState as S;
        let next = match (self, event) {
            (S::Installed | S::Resolved | S::ResolveFailed, E::Resolved) => S::Resolved,
            // Still resolvable: it stays unloaded until it is activated again.
            (S::Unloaded, E::Resolved) => S::Unloaded,
            (S::Installed | S::Resolved | S::ResolveFailed | S::Unloaded, E::ResolveFailed) => {
                S::ResolveFailed
            }
            (S::Resolved | S::Unloaded, E::Activate) => S::Active,
            (S::Active, E::Unload) => S::Unloaded,
            // An active plugin is unloaded (or restarted) before it can be disabled.
            (
                S::Installed | S::Resolved | S::ResolveFailed | S::Unloaded | S::Quarantined,
                E::Disable,
            ) => S::Disabled,
            (S::Disabled, E::Enable) => S::Installed,
            (S::PendingRestart, E::RequireRestart) => S::PendingRestart,
            (_, E::RequireRestart) => S::PendingRestart,
            (S::Disabled | S::PendingRestart, E::Quarantine) => {
                return Err(invalid(self, event));
            }
            (_, E::Quarantine) => S::Quarantined,
            (S::Quarantined, E::Restore) => S::Installed,
            _ => return Err(invalid(self, event)),
        };
        Ok(next)
    }
}

fn invalid(state: PluginState, event: PluginEvent) -> Error {
    Error::new("plugin.state.invalid-transition")
        .with("state", format!("{state:?}"))
        .with("event", format!("{event:?}"))
}

#[cfg(test)]
#[path = "state_test.rs"]
mod tests;
