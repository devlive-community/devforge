//! The .NET SDKs to download, from Microsoft's list of releases.

use std::sync::LazyLock;

use devforge_base::Result;
use devforge_fetched::releases::json;
use devforge_fetched::{Release, Releases, Sum};
use devforge_process_sdk::Host;
use serde_json::Value;

const LIST: &str =
    "https://builds.dotnet.microsoft.com/dotnet/release-metadata/releases-index.json";
/// The oldest .NET the plugin works with.
const OLDEST: u64 = 8;

pub static DOTNET: LazyLock<Releases> =
    LazyLock::new(|| Releases::new(("microsoft", ".NET SDK"), 1, read));

/// What the list calls this system, and the file for it.
fn here() -> (String, String) {
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        arch => arch,
    };
    let (system, ending) = match std::env::consts::OS {
        "macos" => ("osx", "tar.gz"),
        "windows" => ("win", "zip"),
        _ => ("linux", "tar.gz"),
    };
    let rid = format!("{system}-{arch}");
    let file = format!("dotnet-sdk-{rid}.{ending}");
    (rid, file)
}

fn read(host: &Host) -> Result<Vec<Release>> {
    let index = json(host, LIST)?;
    let mut found = Vec::new();
    for channel in index["releases-index"].as_array().into_iter().flatten() {
        let version = channel["channel-version"].as_str().unwrap_or_default();
        let major = version
            .split('.')
            .next()
            .and_then(|n| n.parse::<u64>().ok());
        if major.is_none_or(|major| major < OLDEST) {
            continue;
        }
        if let Some(url) = channel["releases.json"].as_str() {
            let lts = channel["release-type"] == "lts";
            found.extend(sdks(&json(host, url)?, lts));
        }
    }
    Ok(found)
}

/// The SDKs for this system in the releases of one channel.
fn sdks(channel: &Value, lts: bool) -> Vec<Release> {
    let (rid, name) = here();
    let releases = channel["releases"].as_array().into_iter().flatten();
    let sdks = releases.flat_map(|one| match one["sdks"].as_array() {
        Some(sdks) => sdks.iter().collect(),
        None => vec![&one["sdk"]],
    });
    let mut found: Vec<Release> = sdks
        .filter_map(|sdk| {
            let mut files = sdk["files"].as_array()?.iter();
            let file = files.find(|file| file["rid"] == rid && file["name"] == name)?;
            Some(Release {
                version: sdk["version"].as_str()?.into(),
                url: file["url"].as_str()?.into(),
                sum: Sum::Sha512(file["hash"].as_str()?.into()),
                size: None,
                lts,
            })
        })
        .collect();
    found.dedup_by(|a, b| a.version == b.version);
    found
}

#[cfg(test)]
#[path = "releases_test.rs"]
mod tests;
