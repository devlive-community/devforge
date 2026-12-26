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

/// A jar of Maven Central.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Artifact {
    /// Its group, as the folders of a repository.
    pub group: &'static str,
    pub name: &'static str,
}

const PLATFORM: &str = "org/junit/platform";
/// What runs JUnit 4's tests on the platform, for projects that have JUnit 4 alone: Maven and
/// Gradle run those without the platform. All of it runs on Java 8.
pub const VINTAGE: [(Artifact, &str); 5] = [
    (
        Artifact {
            group: "org/junit/vintage",
            name: "junit-vintage-engine",
        },
        "5.10.1",
    ),
    (
        Artifact {
            group: PLATFORM,
            name: ENGINE,
        },
        "1.10.1",
    ),
    (
        Artifact {
            group: PLATFORM,
            name: "junit-platform-commons",
        },
        "1.10.1",
    ),
    (LAUNCHER_JAR, "1.10.1"),
    (
        Artifact {
            group: "org/opentest4j",
            name: "opentest4j",
        },
        "1.3.0",
    ),
];
pub const LAUNCHER_JAR: Artifact = Artifact {
    group: PLATFORM,
    name: LAUNCHER,
};

/// The version of JUnit 4 (or 3) on `classpath`, if it is there.
pub fn junit4_version(classpath: &[PathBuf]) -> Option<String> {
    classpath.iter().find_map(|path| jar_version(path, "junit"))
}

/// Whether the Vintage engine runs the tests of JUnit `version`: from 4.12 on.
pub fn runs_on_vintage(version: &str) -> bool {
    let mut parts = version
        .split(['.', '-'])
        .map(|part| part.parse::<u32>().unwrap_or(0));
    parts.next() == Some(4) && parts.next().is_some_and(|minor| minor >= 12)
}

pub const ENGINE: &str = "junit-platform-engine";
pub const LAUNCHER: &str = "junit-platform-launcher";
/// Maven Central.
pub const CENTRAL: &str = "https://repo.maven.apache.org/maven2";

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

impl Artifact {
    /// The jar's file name for `version`.
    pub fn file_name(self, version: &str) -> String {
        format!("{}-{version}.jar", self.name)
    }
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

/// The jar of `version` already on this machine: in `maven` (a repository), Gradle's
/// cache under `home`, or `data` (the plugin's folder).
pub fn local_jar(
    artifact: Artifact,
    version: &str,
    maven: &Path,
    home: &Path,
    data: Option<&Path>,
) -> Option<PathBuf> {
    if !plain(version) {
        return None;
    }
    let name = artifact.file_name(version);
    let in_maven = maven
        .join(artifact.group)
        .join(artifact.name)
        .join(version)
        .join(&name);
    if in_maven.is_file() {
        return Some(in_maven);
    }
    let gradle = home
        .join(".gradle/caches/modules-2/files-2.1")
        .join(artifact.group.replace('/', "."))
        .join(artifact.name)
        .join(version);
    if let Ok(hashes) = std::fs::read_dir(&gradle) {
        for hash in hashes.flatten() {
            let jar = hash.path().join(&name);
            if jar.is_file() {
                return Some(jar);
            }
        }
    }
    let kept = data?.join(downloaded(artifact, version));
    kept.is_file().then_some(kept)
}

/// Where a downloaded jar goes, relative to the plugin's data folder.
pub fn downloaded(artifact: Artifact, version: &str) -> String {
    format!("launchers/{}", artifact.file_name(version))
}

/// The jar's URL on Maven Central.
pub fn url(artifact: Artifact, version: &str) -> String {
    let Artifact { group, name } = artifact;
    format!(
        "{CENTRAL}/{group}/{name}/{version}/{}",
        artifact.file_name(version)
    )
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
