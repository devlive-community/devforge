//! The releases of Python to download: python.org has only installers for macOS and Windows, so
//! those of python-build-standalone, which run from any folder. Its last release has the last
//! version of each line.

use devforge_base::Error;
use std::sync::LazyLock;

use devforge_base::Result;
use devforge_fetched::releases::{json, text};
use devforge_fetched::{Release, Releases, Sum};
use devforge_native::sdk::version;
use devforge_process_sdk::Host;

const LATEST: &str = "https://raw.githubusercontent.com/astral-sh/python-build-standalone/latest-release/latest-release.json";

pub static PYTHON: LazyLock<Releases> = LazyLock::new(|| {
    Releases::new(
        (
            "python-build-standalone",
            "CPython (python-build-standalone)",
        ),
        2,
        read,
    )
});

/// What its files call this system.
fn here() -> String {
    let system = match std::env::consts::OS {
        "macos" => "apple-darwin",
        "windows" => "pc-windows-msvc",
        _ => "unknown-linux-gnu",
    };
    format!("{}-{system}", std::env::consts::ARCH)
}

fn read(host: &Host) -> Result<Vec<Release>> {
    let latest = json(host, LATEST)?;
    let from = latest["asset_url_prefix"]
        .as_str()
        .filter(|from| from.starts_with("https://github.com/"))
        .ok_or_else(|| Error::new("toolchain.download-invalid").with("reason", LATEST))?;
    let sums = text(host, &format!("{from}/SHA256SUMS"))?;
    Ok(listed(&sums, from, &here()))
}

/// Those for `system` in the list `sums` of a release's files at `from`.
fn listed(sums: &str, from: &str, system: &str) -> Vec<Release> {
    let ending = format!("-{system}-install_only_stripped.tar.gz");
    sums.lines()
        .filter_map(|line| {
            let (sum, file) = line.split_once("  ")?;
            let name = file
                .strip_prefix("cpython-")?
                .strip_suffix(ending.as_str())?;
            let (own, _) = name.split_once('+')?;
            Some(Release {
                version: version(own)?,
                url: format!("{from}/{}", file.replace('+', "%2B")),
                sum: Sum::Sha256(sum.into()),
                size: None,
                lts: false,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "releases_test.rs"]
mod tests;
