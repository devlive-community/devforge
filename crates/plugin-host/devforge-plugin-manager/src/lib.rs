//! The plugin manager: which plugins exist, what state each is in, and what they contribute.

mod registry;
mod state;

pub use registry::{
    InstallReason, Origin, PLUGIN_STATE_CHANGED, PluginRecord, PluginRegistry, PluginStateChanged,
};
pub use state::{PluginEvent, PluginState};
