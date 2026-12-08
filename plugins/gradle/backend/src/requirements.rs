//! What Gradle a project asks for, read from the files at its root.
//!
//! In the order they count (the first found is the requirement; the others only explain):
//!
//! 1. the Gradle Wrapper: the version in `distributionUrl` of
//!    `gradle/wrapper/gradle-wrapper.properties`;
//! 2. version files: `.sdkmanrc` (`gradle=8.10`), `.tool-versions` (`gradle 8.10`) and
//!    `mise.toml` / `.mise.toml` (`[tools] gradle = "8.10"`);
//! 3. a build script (`settings.gradle(.kts)` or `build.gradle(.kts)`) alone: any Gradle.
//!
//! A pinned version is asked for as written (`8.10` is 8.10 and its patches, `8` any 8.x) and
//! is the one recommended for download; with only a build script, nothing is recommended and
//! the newest release is offered. A project with none of these files asks for nothing.

use std::fs;
use std::path::Path;

use serde::Serialize;

/// Where a requirement was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    /// Relative to the project, with `/`.
    pub file: String,
    /// What the file says, as written.
    pub detail: String,
}

/// One requirement, in the toolchains plugin's shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Requirement {
    pub kind: &'static str,
    /// `8.10`, `8` or `*`.
    pub version: String,
    /// The version to download when none installed meets it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
    pub source: Source,
}

const WRAPPER: &str = "gradle/wrapper/gradle-wrapper.properties";
const BUILD_SCRIPTS: [&str; 4] = [
    "settings.gradle.kts",
    "settings.gradle",
    "build.gradle.kts",
    "build.gradle",
];

/// What the project at `root` asks for, strongest first.
pub fn read(root: &Path) -> Vec<Requirement> {
    let text = |name: &str| fs::read_to_string(root.join(name)).ok();
    let mut found = Vec::new();
    if let Some((version, detail)) = text(WRAPPER).as_deref().and_then(wrapper) {
        found.push(pinned(WRAPPER, version, detail));
    }
    if let Some((version, detail)) = text(".sdkmanrc").as_deref().and_then(sdkmanrc) {
        found.push(pinned(".sdkmanrc", version, detail));
    }
    if let Some((version, detail)) = text(".tool-versions").as_deref().and_then(tool_versions) {
        found.push(pinned(".tool-versions", version, detail));
    }
    for name in ["mise.toml", ".mise.toml"] {
        if let Some((version, detail)) = text(name).as_deref().and_then(mise) {
            found.push(pinned(name, version, detail));
        }
    }
    if found.is_empty()
        && let Some(script) = BUILD_SCRIPTS.iter().find(|name| root.join(name).is_file())
    {
        found.push(Requirement {
            kind: "gradle",
            version: "*".into(),
            recommended: None,
            source: Source {
                file: (*script).to_string(),
                detail: (*script).to_string(),
            },
        });
    }
    found
}

fn pinned(file: &str, version: String, detail: String) -> Requirement {
    Requirement {
        kind: "gradle",
        recommended: Some(version.clone()),
        version,
        source: Source {
            file: file.to_string(),
            detail,
        },
    }
}

/// Whether `text` is a Gradle version as projects pin it: `8`, `8.10`, `8.14.2`, `9.0-rc-1`.
fn is_version(text: &str) -> bool {
    let core = text.split('-').next().unwrap_or_default();
    !core.is_empty()
        && core
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

fn version(text: &str) -> Option<String> {
    let text = text.trim().trim_matches(|c| c == '"' || c == '\'');
    is_version(text).then(|| text.to_string())
}

/// `distributionUrl=https\://services.gradle.org/distributions/gradle-8.10-bin.zip` (`-all`
/// too).
pub fn wrapper(text: &str) -> Option<(String, String)> {
    let url = lines(text).find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "distributionUrl").then(|| value.trim())
    })?;
    let name = url.rsplit('/').next()?;
    let rest = name.strip_prefix("gradle-")?.strip_suffix(".zip")?;
    let found = rest
        .strip_suffix("-bin")
        .or_else(|| rest.strip_suffix("-all"))?;
    Some((version(found)?, format!("distributionUrl={url}")))
}

/// `gradle=8.10` in `.sdkmanrc`.
pub fn sdkmanrc(text: &str) -> Option<(String, String)> {
    let value = lines(text).find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "gradle").then(|| value.trim())
    })?;
    Some((version(value)?, format!("gradle={value}")))
}

/// The `gradle` line of `.tool-versions`; its first version counts.
pub fn tool_versions(text: &str) -> Option<(String, String)> {
    let line = lines(text).find(|line| line.split_whitespace().next() == Some("gradle"))?;
    Some((version(line.split_whitespace().nth(1)?)?, line.to_string()))
}

/// `gradle = "8.10"` (or `["8.10", ..]`) in the `[tools]` table of `mise.toml`.
pub fn mise(text: &str) -> Option<(String, String)> {
    let mut in_tools = false;
    for line in lines(text) {
        if line.starts_with('[') {
            in_tools = line == "[tools]";
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if in_tools && key.trim().trim_matches('"') == "gradle" {
            let value = value.trim().trim_start_matches('[');
            let first = value.split(',').next()?.trim().trim_end_matches(']');
            return Some((
                version(first)?,
                format!("gradle = {}", value.trim_end_matches(']')),
            ));
        }
    }
    None
}

/// Lines without comments (`#`) or blanks.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(|line| line.split('#').next().unwrap_or_default().trim())
        .filter(|line| !line.is_empty())
}

#[cfg(test)]
#[path = "requirements_test.rs"]
mod tests;
