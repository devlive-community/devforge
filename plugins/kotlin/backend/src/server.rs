//! The Kotlin language server as its makers release it, for a computer that has none. They take
//! older builds away, so the last one is asked for each time; its checksum is beside it.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_fetched::{Package, allowed, latest_release};
use devforge_process_sdk::{Component, Host};
use serde_json::Value;

pub const NAME: &str = "kotlin-server";
const WHY: &str = "download.server";
/// About how large the download is, whichever the last release and the system.
const ABOUT_SIZE: u64 = 370_000_000;
/// Says which program starts it on this system.
const ABOUT: &str = "product-info.json";
const DOWNLOADS: &str = "https://download.jetbrains.com/language-server/kotlin-server"; // df-allow: forbidden-words the makers' download host

/// The program of the server downloaded into `data`.
pub fn here(data: &Path) -> Option<PathBuf> {
    let about = Package::here(data, NAME, ABOUT)?;
    let info: Value = serde_json::from_str(&std::fs::read_to_string(&about).ok()?).ok()?;
    let program = info["launch"][0]["launcherPath"].as_str()?;
    Some(about.parent()?.join(program)).filter(|program| program.is_file())
}

/// The file of build `version` for the system called `os` and `arch` as Rust names them.
fn file(version: &str, os: &str, arch: &str) -> Option<String> {
    let machine = match arch {
        "x86_64" => "",
        "aarch64" => "-aarch64",
        _ => return None,
    };
    let kind = match os {
        "macos" => "sit",
        "linux" => "tar.gz",
        "windows" => "win.zip",
        _ => return None,
    };
    Some(format!("{NAME}-{version}{machine}.{kind}"))
}

/// Asks the user, then downloads the last release into `data`.
pub fn get(host: &Host, data: &Path, wanted: bool) -> Result<()> {
    // Before anything is asked of the network.
    let component = Component {
        name: NAME.into(),
        license: Some("Apache-2.0".into()),
        why: Some(WHY.into()),
        urls: vec![DOWNLOADS.into()],
        size: Some(ABOUT_SIZE),
        setting: Some(crate::OWN_SERVER.into()),
        wanted,
        ..Component::default()
    };
    allowed(host, component)?;
    Package::download_found(host, NAME, data, || package(host)).map(drop)
}

/// The last release for this system.
fn package(host: &Host) -> Result<Package> {
    let tag = latest_release(host, "Kotlin/kotlin-lsp")?;
    let version = tag.rsplit('/').next().unwrap_or(&tag);
    let version = version.trim_start_matches('v');
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let file = file(version, os, arch).ok_or_else(|| {
        Error::new("kotlin.server-unsupported").with("system", format!("{os} {arch}"))
    })?;
    let url = format!("{DOWNLOADS}/{version}/{file}");
    let sums = host.fetch(&format!("{url}.sha256"), None)?;
    let sha256 = sums.text.split_whitespace().next().unwrap_or_default();
    if sums.status != 200 || sha256.len() != 64 {
        return Err(Error::new("download.http-status")
            .with("status", sums.status.to_string())
            .with("url", format!("{url}.sha256")));
    }
    Ok(Package {
        name: NAME.into(),
        version: version.into(),
        license: Some("Apache-2.0".into()),
        why: WHY.into(),
        setting: Some(crate::OWN_SERVER.into()),
        sha256: sha256.into(),
        size: None,
        entry: ABOUT.into(),
        url,
    })
}

#[cfg(test)]
#[path = "server_test.rs"]
mod tests;
