//! Sources jars: the `-sources.jar` of an artifact version, from the local repositories (see
//! [`crate::index`]), else downloaded earlier into the plugin's data folder, else downloaded
//! now from Maven Central.
//!
//! Before downloading, Central is asked for the jar's `.sha1`, which it publishes for every
//! file it holds: none means the version has no sources there, and nothing is downloaded. The
//! download is checked against the `.sha512` or `.sha256` Central publishes beside it when
//! there is one, else (most artifacts) against the `.sha1` once it is here.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::index::Index;

/// Where artifacts come from.
pub const CENTRAL: &str = "https://repo.maven.apache.org/maven2";

/// An artifact version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coordinates {
    pub group: String,
    pub artifact: String,
    pub version: String,
}

pub(crate) fn plain(part: &str) -> bool {
    !part.is_empty()
        && !part.contains("..")
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
}

impl Coordinates {
    /// Whether every part is safe in a path and a URL.
    pub fn check(&self) -> Result<()> {
        if [&self.group, &self.artifact, &self.version]
            .iter()
            .all(|part| plain(part))
        {
            Ok(())
        } else {
            Err(Error::new("jvm-repository.coordinates-invalid").with(
                "coordinates",
                format!("{}:{}:{}", self.group, self.artifact, self.version),
            ))
        }
    }

    /// The sources jar's path in the Maven layout: `<group path>/<artifact>/<version>/<file>`.
    pub fn path(&self) -> String {
        format!(
            "{}/{}/{}/{}-{}-sources.jar",
            self.group.replace('.', "/"),
            self.artifact,
            self.version,
            self.artifact,
            self.version
        )
    }

    /// Where a download of it is kept, relative to the plugin's data folder.
    pub fn kept(&self) -> String {
        format!("sources/{}", self.path())
    }

    pub fn url(&self) -> String {
        format!("{CENTRAL}/{}", self.path())
    }
}

/// The sources jar of `coordinates` already on this machine.
pub fn local(index: &Index, data: Option<&Path>, coordinates: &Coordinates) -> Option<PathBuf> {
    let indexed = index
        .get(&coordinates.group, &coordinates.artifact)
        .and_then(|artifact| {
            artifact
                .versions
                .iter()
                .find(|version| version.version == coordinates.version)
        })
        .and_then(|version| version.sources.clone())
        .filter(|path| path.is_file());
    indexed.or_else(|| {
        let kept = data?.join(coordinates.kept());
        kept.is_file().then_some(kept)
    })
}

/// The checksum to check a download against: Central's `.sha512`, else its `.sha256`.
/// `fetch` reads a URL, answering `None` when it is not there.
pub fn checksum(
    url: &str,
    fetch: &mut dyn FnMut(&str) -> Result<Option<String>>,
) -> Result<Option<Value>> {
    for (algorithm, length) in [("sha512", 128), ("sha256", 64)] {
        if let Some(text) = fetch(&format!("{url}.{algorithm}"))? {
            let digest = text.split_whitespace().next().unwrap_or_default();
            if digest.len() == length && digest.chars().all(|c| c.is_ascii_hexdigit()) {
                return Ok(Some(
                    json!({ "algorithm": algorithm, "value": digest.to_ascii_lowercase() }),
                ));
            }
        }
    }
    Ok(None)
}

/// The SHA-1 of a `.sha1` file: its first word, 40 hex digits.
pub fn parse_sha1(text: &str) -> Option<String> {
    let digest = text.split_whitespace().next()?;
    (digest.len() == 40 && digest.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| digest.to_ascii_lowercase())
}

/// Whether the file at `path` has the SHA-1 `expected`; a file that does not is removed.
pub fn check_sha1(path: &Path, expected: &str) -> Result<()> {
    use sha1::{Digest, Sha1};
    let bytes = std::fs::read(path)
        .map_err(|e| Error::new("jvm-repository.unreadable").with("reason", e.to_string()))?;
    let actual: String = Sha1::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if actual == expected {
        return Ok(());
    }
    let _ = std::fs::remove_file(path);
    Err(Error::new("jvm-repository.checksum-mismatch").with("path", path.display().to_string()))
}

#[cfg(test)]
#[path = "sources_test.rs"]
mod tests;
