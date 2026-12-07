//! The WASM plugin host.
//!
//! Plugin components target the `devforge:platform` `plugin-world`. Each plugin gets its own
//! store; every import goes through [`HostApi`], which the plugin manager implements on top of
//! the platform services. WASI is linked with an empty context, so a component built with a
//! standard library links but reaches nothing (no files, environment, sockets or clocks
//! beyond the monotonic one) except through the platform interfaces, and those reach only
//! what the plugin's granted [`Capabilities`] cover.

mod aot;
mod api;
mod bindings;
#[cfg(test)]
mod fixture;
mod host;
mod instance;
mod limits;
mod loader;
mod permission;

pub use aot::{AotCache, CacheOutcome};
pub use api::{HostApi, LogLevel, Unsupported};
pub use bindings::wit;
pub use devforge_plugin_manifest::{Access, Capabilities, FsScope};
pub use instance::{WasmEngine, WasmPlugin};
pub use limits::{Budget, Limits};
pub use loader::WasmLoader;
