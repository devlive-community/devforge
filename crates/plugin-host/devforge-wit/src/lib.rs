//! The WIT packages plugins are written against.
//!
//! The `.wit` sources live in the repository's `wit/` directory, one directory per package.
//! Minor versions only add; a new major version is added next to the old one and both are
//! served for at least one major release.

use std::path::PathBuf;

/// The platform package.
pub const PLATFORM_PACKAGE: &str = "devforge:platform@1.0.0";

/// The world plugin components target.
pub const PLUGIN_WORLD: &str = "plugin-world";

/// Interfaces of the platform package a component may import, each guarded by a permission.
pub const PLATFORM_IMPORTS: &[&str] = &[
    "logging",
    "settings",
    "commands",
    "notifications",
    "tasks",
    "vfs",
    "workspace",
    "bus",
    "process",
    "http",
    "secrets",
    "entitlements",
];

/// Directory of the platform package sources.
pub fn platform_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../wit/platform")
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
