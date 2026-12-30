//! The releases of Node.js to download, from nodejs.org.

use std::sync::LazyLock;

use devforge_fetched::releases::json;
use devforge_fetched::{Release, Releases, Sum};
use serde_json::Value;

const FROM: &str = "https://nodejs.org/dist";

pub static NODE: LazyLock<Releases> = LazyLock::new(|| {
    Releases::new(("nodejs.org", "Node.js"), 1, |host| {
        Ok(read(&json(host, &format!("{FROM}/index.json"))?))
    })
});

/// How the list calls the archive for this system, how its file is called, and its ending.
fn here() -> Option<(String, String, &'static str)> {
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        _ => return None,
    };
    Some(match std::env::consts::OS {
        "macos" => (
            format!("osx-{arch}-tar"),
            format!("darwin-{arch}"),
            "tar.gz",
        ),
        "windows" => (format!("win-{arch}-zip"), format!("win-{arch}"), "zip"),
        _ => (format!("linux-{arch}"), format!("linux-{arch}"), "tar.gz"),
    })
}

fn read(list: &Value) -> Vec<Release> {
    let Some((listed, name, ending)) = here() else {
        return Vec::new();
    };
    let versions = list.as_array().into_iter().flatten();
    let versions = versions.filter(|one| {
        let files = one["files"].as_array();
        files.is_some_and(|files| files.iter().any(|file| *file == listed))
    });
    versions
        .filter_map(|one| {
            let version = one["version"].as_str()?.trim_start_matches('v');
            Some(Release {
                version: version.into(),
                url: format!("{FROM}/v{version}/node-v{version}-{name}.{ending}"),
                sum: Sum::In(format!("{FROM}/v{version}/SHASUMS256.txt")),
                size: None,
                // The name of its line, or `false`.
                lts: one["lts"].is_string(),
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "releases_test.rs"]
mod tests;
