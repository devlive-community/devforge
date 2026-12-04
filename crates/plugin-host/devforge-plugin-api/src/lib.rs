//! The Rust plugin API.
//!
//! First-party language engines are linked into the IDE and implement [`Plugin`]. Each is
//! described by a [`NativePluginDescriptor`] carrying its embedded `plugin.toml`, so the plugin
//! manager treats native plugins exactly like packaged ones: same manifest, same resolution,
//! same declarative contributions. The API mirrors the WIT interfaces offered to WASM plugins.

mod context;
mod plugin;

pub use context::PluginContext;
pub use plugin::{NativeCatalog, NativePluginDescriptor, Plugin};
