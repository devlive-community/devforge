//! The bootstrapper: work done before any plugin is loaded.
//!
//! Plugin changes that could not be applied at runtime are recorded in the pending-actions
//! journal; [`apply_pending`] carries them out at the next start.

mod layout;
mod pending;

pub use layout::PluginDirs;
pub use pending::{PendingReport, apply_pending};
