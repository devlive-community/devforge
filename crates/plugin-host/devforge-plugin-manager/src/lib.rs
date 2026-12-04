//! The plugin manager: which plugins exist, what state each is in, and what they contribute.

mod activation;
mod contributions;
mod registry;
mod state;

pub use activation::{ActivationIndex, Trigger, glob_matches};
pub use contributions::{
    ACTIONS_POINT, Contributions, PluginExtension, SETTINGS_POINT, load_contributions,
    unload_contributions,
};
pub use registry::{
    InstallReason, Origin, PLUGIN_STATE_CHANGED, PluginRecord, PluginRegistry, PluginStateChanged,
};
pub use state::{PluginEvent, PluginState};
