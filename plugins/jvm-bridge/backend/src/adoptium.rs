//! Where the sidecar's Java runtime comes from: the latest Eclipse Temurin JDK of [`FEATURE`]
//! for this machine, as the Adoptium API lists it.
//!
//! The Java version is the plugin's, not the user's: it moves with the plugin, so a new
//! version of the plugin may ask for a newer runtime. It is a JDK, though a JRE would run the
//! sidecar: the Java language server debugs programs through `jdk.jdi`, which only JDKs have.
//!
//! Errors: `bridge.catalog-invalid` (`reason`) when the answer is unreadable and
//! `bridge.runtime-unavailable` (`os`, `arch`) when nothing is published for this machine.

use devforge_base::{Error, Result};
use serde::Deserialize;

/// The Java version the sidecar runs on, and what plugins borrowing the runtime get: Java 25,
/// which Eclipse JDT LS needs.
pub const FEATURE: u32 = 25;
/// The Adoptium API.
pub const API: &str = "https://api.adoptium.net/v3";

/// A machine as the Adoptium API names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    /// `mac`, `linux`, `alpine-linux` or `windows`.
    pub os: &'static str,
    /// `x64`, `aarch64`, `x86`, `arm`, `ppc64le`, `s390x` or `riscv64`.
    pub arch: &'static str,
}

impl Machine {
    pub fn current() -> Self {
        let os = match std::env::consts::OS {
            "macos" => "mac",
            "windows" => "windows",
            _ if cfg!(target_env = "musl") => "alpine-linux",
            _ => "linux",
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "aarch64",
            "x86" => "x86",
            "arm" => "arm",
            "powerpc64" => "ppc64le",
            "s390x" => "s390x",
            "riscv64" => "riscv64",
            other => other,
        };
        Self { os, arch }
    }
}

/// The runtime to download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// `jdk-25.0.2.1+4`.
    pub name: String,
    /// `25.0.2.1+4`.
    pub version: String,
    pub url: String,
    pub filename: String,
    /// Lowercase hex.
    pub sha256: String,
    pub size: Option<u64>,
}

/// The address listing the latest JDK of `feature` for `machine`.
pub fn latest_url(feature: u32, machine: &Machine) -> String {
    format!(
        "{API}/assets/latest/{feature}/hotspot?architecture={}&image_type=jdk&os={}&vendor=eclipse",
        machine.arch, machine.os
    )
}

#[derive(Deserialize)]
struct Asset {
    binary: Binary,
    release_name: String,
    version: AssetVersion,
}

#[derive(Deserialize)]
struct Binary {
    package: Package,
}

#[derive(Deserialize)]
struct Package {
    link: String,
    name: String,
    checksum: String,
    #[serde(default)]
    size: Option<u64>,
}

#[derive(Deserialize)]
struct AssetVersion {
    openjdk_version: String,
}

/// The release `text` (the answer to [`latest_url`]) lists for `machine`.
pub fn parse_latest(text: &str, machine: &Machine) -> Result<Release> {
    let invalid = |reason: &str| Error::new("bridge.catalog-invalid").with("reason", reason);
    let assets: Vec<Asset> = serde_json::from_str(text).map_err(|e| invalid(&e.to_string()))?;
    let Some(asset) = assets.into_iter().next() else {
        return Err(Error::new("bridge.runtime-unavailable")
            .with("os", machine.os)
            .with("arch", machine.arch));
    };
    let package = asset.binary.package;
    let sha256 = package.checksum.to_ascii_lowercase();
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid("checksum"));
    }
    if !package.link.starts_with("https://") {
        return Err(invalid("link"));
    }
    let safe_name = !package.name.is_empty()
        && !package.name.contains(['/', '\\'])
        && !package.name.starts_with('.');
    if !safe_name {
        return Err(invalid("name"));
    }
    let version = asset
        .version
        .openjdk_version
        .trim_end_matches("-LTS")
        .to_string();
    Ok(Release {
        name: asset.release_name,
        version,
        url: package.link,
        filename: package.name,
        sha256,
        size: package.size,
    })
}

#[cfg(test)]
#[path = "adoptium_test.rs"]
mod tests;
