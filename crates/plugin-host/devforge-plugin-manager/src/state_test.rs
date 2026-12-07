use super::{PluginEvent as E, PluginState as S};

#[test]
fn follows_the_lifecycle() {
    let mut state = S::Installed;
    for (event, expected) in [
        (E::Resolved, S::Resolved),
        (E::Activate, S::Active),
        (E::Unload, S::Unloaded),
        (E::Resolved, S::Unloaded),
        (E::Activate, S::Active),
        (E::Quarantine, S::Quarantined),
        (E::Restore, S::Installed),
        (E::Disable, S::Disabled),
        (E::Enable, S::Installed),
        (E::ResolveFailed, S::ResolveFailed),
        (E::RequireRestart, S::PendingRestart),
    ] {
        state = state.apply(event).expect("transition");
        assert_eq!(state, expected);
    }
}

#[test]
fn rejects_impossible_transitions() {
    for (state, event) in [
        (S::Installed, E::Activate),
        (S::ResolveFailed, E::Activate),
        (S::Active, E::Disable),
        (S::Disabled, E::Activate),
        (S::Disabled, E::Quarantine),
        (S::Resolved, E::Restore),
        (S::PendingRestart, E::Enable),
    ] {
        let error = state.apply(event).expect_err("invalid");
        assert_eq!(error.code(), "plugin.state.invalid-transition");
    }
    assert!(S::Resolved.contributes() && S::Active.contributes());
    assert!(!S::Disabled.contributes() && !S::Quarantined.contributes());
}
