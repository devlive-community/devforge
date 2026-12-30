//! The releases of Go to download, from go.dev.

use std::sync::LazyLock;

use devforge_fetched::releases::json;
use devforge_fetched::{Release, Releases, Sum};
use devforge_native::sdk::version;
use serde_json::Value;

/// Every file of every version.
const LIST: &str = "https://go.dev/dl/?mode=json&include=all";

pub static GO: LazyLock<Releases> =
    LazyLock::new(|| Releases::new(("go.dev", "Go"), 2, |host| Ok(read(&json(host, LIST)?))));

/// What Go calls this system and its architecture.
fn here() -> (&'static str, &'static str) {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        os => os,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        arch => arch,
    };
    (os, arch)
}

fn read(list: &Value) -> Vec<Release> {
    let versions = list.as_array().into_iter().flatten();
    versions.filter_map(|one| release(one, here())).collect()
}

fn release(one: &Value, (os, arch): (&str, &str)) -> Option<Release> {
    let mut files = one["files"].as_array()?.iter();
    let file = files.find(|f| f["os"] == os && f["arch"] == arch && f["kind"] == "archive")?;
    Some(Release {
        version: version(one["version"].as_str()?)?,
        url: format!("https://go.dev/dl/{}", file["filename"].as_str()?),
        sum: Sum::Sha256(
            file["sha256"]
                .as_str()
                .filter(|sum| !sum.is_empty())?
                .into(),
        ),
        size: file["size"].as_u64(),
        lts: false,
    })
}

#[cfg(test)]
#[path = "releases_test.rs"]
mod tests;
