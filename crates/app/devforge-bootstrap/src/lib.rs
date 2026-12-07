//! The bootstrapper: work done before any plugin is loaded.
//!
//! Plugin changes that could not be applied at runtime are recorded in the pending-actions
//! journal; [`apply_pending`] carries them out at the next start. The [`Sentinel`] notices
//! starts that never finished and switches to safe mode when they repeat.

mod layout;
mod pending;
mod sentinel;

pub use layout::PluginDirs;
pub use pending::{PendingReport, apply_pending};
pub use sentinel::{
    SAFE_MODE_AFTER, SafeReason, Sentinel, StartupCheck, StartupMode, StartupOptions,
    loads_in_safe_mode,
};
