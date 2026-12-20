//! Releases on offer, and which of them a user gets.

use std::collections::BTreeMap;

use devforge_plugin_sign::Target;
use semver::Version;
use serde::{Deserialize, Serialize};

/// How steady the releases a user wants are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    #[default]
    Stable,
    Beta,
    Nightly,
}

impl Channel {
    /// Whether a user on this channel is offered a release of `release`: their own channel's
    /// and steadier ones'.
    pub fn accepts(self, release: Channel) -> bool {
        release <= self
    }

    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(text.to_string())).ok()
    }
}

/// What a release file is, and so how it is put in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Format {
    /// A gzipped tar holding one `*.app` bundle (macOS).
    MacApp,
    /// An installer the user runs (Windows).
    WindowsInstaller,
    /// An AppImage replacing the running one (Linux).
    AppImage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    /// Its target path in the repository.
    pub path: String,
    pub length: u64,
    pub version: Version,
    pub channel: Channel,
    pub format: Format,
    /// What changed, by locale.
    pub notes: BTreeMap<String, String>,
}

impl Release {
    /// Its file name.
    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// Its notes in `locale`, else in English.
    pub fn notes_in(&self, locale: &str) -> Option<&str> {
        [locale, "en"]
            .iter()
            .find_map(|l| self.notes.get(*l))
            .map(String::as_str)
    }
}

#[derive(Deserialize)]
struct Described {
    version: Version,
    channel: Channel,
    format: Format,
    #[serde(default)]
    notes: BTreeMap<String, String>,
}

/// The build this process is, as release targets name it: `<os>-<arch>`, e.g. `macos-aarch64`.
pub fn current_target() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// The newest release for `target` a user on `channel` is offered above `current`; targets
/// that do not describe a release are ignored.
pub fn choose(
    targets: &BTreeMap<String, Target>,
    channel: Channel,
    current: &Version,
    target: &str,
) -> Option<Release> {
    let prefix = format!("app/{target}/");
    targets
        .iter()
        .filter(|(path, _)| path.starts_with(&prefix))
        .filter_map(|(path, found)| {
            let described: Described =
                serde_json::from_value(found.custom.as_ref()?.get("release")?.clone()).ok()?;
            let in_folder = path[prefix.len()..]
                .split_once('/')
                .is_some_and(|(version, file)| {
                    version == described.version.to_string() && !file.contains('/')
                });
            in_folder.then(|| Release {
                path: path.clone(),
                length: found.length,
                version: described.version,
                channel: described.channel,
                format: described.format,
                notes: described.notes,
            })
        })
        .filter(|release| channel.accepts(release.channel) && release.version > *current)
        .max_by(|a, b| a.version.cmp(&b.version))
}

#[cfg(test)]
#[path = "release_test.rs"]
mod tests;
