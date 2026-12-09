//! The JUnit Platform launcher a run needs, of the same version as the platform the project's
//! tests use (`junit-platform-engine` on their class path): the runner drives the project's
//! own JUnit, and the launcher must match it.
//!
//! The class path may hold it already (a project that asks for it, as Gradle builds do). Else
//! it is taken from where builds keep it, the local Maven repository (`~/.m2/repository`, or
//! the `localRepository` of `~/.m2/settings.xml`) and Gradle's cache, or from the plugin's data
//! folder; else downloaded there from Maven Central, checked against the SHA-256 Central
//! publishes beside it.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};

use crate::model::jar_version;

pub const ENGINE: &str = "junit-platform-engine";
pub const LAUNCHER: &str = "junit-platform-launcher";
/// Where Maven Central keeps the launcher.
pub const CENTRAL: &str =
    "https://repo.maven.apache.org/maven2/org/junit/platform/junit-platform-launcher";

/// The version of the JUnit Platform on `classpath`, if it is there.
pub fn platform_version(classpath: &[PathBuf]) -> Option<String> {
    classpath.iter().find_map(|path| jar_version(path, ENGINE))
}

/// Whether `classpath` holds a launcher already.
pub fn has_launcher(classpath: &[PathBuf]) -> bool {
    classpath
        .iter()
        .any(|path| jar_version(path, LAUNCHER).is_some())
}

/// The launcher jar's file name for `version`.
pub fn file_name(version: &str) -> String {
    format!("{LAUNCHER}-{version}.jar")
}

/// Whether `version` is safe to put in a path or URL.
pub fn plain(version: &str) -> bool {
    !version.is_empty()
        && !version.contains("..")
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// The Maven repository builds use on this machine, given the user's home.
pub fn maven_repository(home: &Path) -> PathBuf {
    let settings = std::fs::read_to_string(home.join(".m2/settings.xml")).unwrap_or_default();
    let configured = settings
        .split_once("<localRepository>")
        .and_then(|(_, rest)| rest.split_once("</localRepository>"))
        .map(|(value, _)| {
            value
                .trim()
                .replace("${user.home}", &home.display().to_string())
        })
        .filter(|value| !value.is_empty());
    configured.map_or_else(|| home.join(".m2/repository"), PathBuf::from)
}

/// The launcher of `version` already on this machine: in `maven` (a repository), Gradle's
/// cache under `home`, or `data` (the plugin's folder).
pub fn local_launcher(
    version: &str,
    maven: &Path,
    home: &Path,
    data: Option<&Path>,
) -> Option<PathBuf> {
    if !plain(version) {
        return None;
    }
    let name = file_name(version);
    let in_maven = maven
        .join("org/junit/platform")
        .join(LAUNCHER)
        .join(version)
        .join(&name);
    if in_maven.is_file() {
        return Some(in_maven);
    }
    let gradle = home
        .join(".gradle/caches/modules-2/files-2.1/org.junit.platform")
        .join(LAUNCHER)
        .join(version);
    if let Ok(hashes) = std::fs::read_dir(&gradle) {
        for hash in hashes.flatten() {
            let jar = hash.path().join(&name);
            if jar.is_file() {
                return Some(jar);
            }
        }
    }
    let kept = data?.join(downloaded(version));
    kept.is_file().then_some(kept)
}

/// Where a downloaded launcher goes, relative to the plugin's data folder.
pub fn downloaded(version: &str) -> String {
    format!("launchers/{}", file_name(version))
}

/// The launcher's URL on Maven Central.
pub fn url(version: &str) -> String {
    format!("{CENTRAL}/{version}/{}", file_name(version))
}

/// The SHA-256 of a `.sha256` file: its first word, 64 hex digits.
pub fn parse_sha256(text: &str) -> Result<String> {
    let digest = text.split_whitespace().next().unwrap_or_default();
    if digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(digest.to_ascii_lowercase())
    } else {
        Err(Error::new("java-test.launcher-checksum"))
    }
}

#[cfg(test)]
#[path = "launcher_test.rs"]
mod tests;
