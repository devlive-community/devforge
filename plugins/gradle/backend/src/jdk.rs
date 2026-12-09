//! The JDK a Gradle build runs on, and the Gradle that runs it.
//!
//! Gradle runs on Java versions up to a limit that grows with its version (its compatibility
//! matrix, [`max_java`]), and Gradle 9 needs Java 17 or later. The JDK is the one the build
//! names (`org.gradle.java.home` in its `gradle.properties`, which Gradle reads itself), else
//! the newest JDK on this machine that the build's Gradle runs on: `JAVA_HOME`'s, `java` on the
//! `PATH`, and on macOS every JDK `/usr/libexec/java_home -V` lists.
//!
//! The Gradle is the build's wrapper (`gradle/wrapper/gradle-wrapper.properties`), else the
//! first one found on this machine (see [`crate::detect`]).

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};

/// The newest Java the Gradle `version` runs on, as Gradle's compatibility matrix says.
pub fn max_java(version: &str) -> u32 {
    let (major, minor) = major_minor(version);
    // (Gradle version from which, Java it runs on)
    const MATRIX: &[((u32, u32), u32)] = &[
        ((9, 1), 25),
        ((8, 14), 24),
        ((8, 10), 23),
        ((8, 8), 22),
        ((8, 5), 21),
        ((8, 3), 20),
        ((7, 6), 19),
        ((7, 5), 18),
        ((7, 3), 17),
        ((7, 0), 16),
        ((6, 7), 15),
        ((6, 3), 14),
        ((6, 0), 13),
        ((5, 4), 12),
        ((5, 0), 11),
    ];
    MATRIX
        .iter()
        .find(|(from, _)| (major, minor) >= *from)
        .map_or(8, |(_, java)| *java)
}

/// The oldest Java the Gradle `version` runs on.
pub fn min_java(version: &str) -> u32 {
    if major_minor(version).0 >= 9 { 17 } else { 8 }
}

fn major_minor(version: &str) -> (u32, u32) {
    let mut parts = version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// The feature version of the JDK at `home` (21 for `21.0.2`, 8 for `1.8.0_392`), from its
/// `release` file.
pub fn java_version(home: &Path) -> Option<u32> {
    let text = std::fs::read_to_string(home.join("release")).ok()?;
    let line = text
        .lines()
        .find(|line| line.starts_with("JAVA_VERSION="))?;
    let version = line["JAVA_VERSION=".len()..].trim().trim_matches('"');
    let mut parts = version.split(['.', '_', '-', '+']);
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

/// Whether `home` is a JDK (or JRE) folder.
fn is_java(home: &Path) -> bool {
    let java = if cfg!(windows) { "java.exe" } else { "java" };
    home.join("bin").join(java).is_file()
}

/// The JDK folders `/usr/libexec/java_home -V` lists (on its standard error).
pub fn parse_java_home_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|line| {
            let at = line.find(" /")?;
            Some(PathBuf::from(line[at + 1..].trim()))
        })
        .collect()
}

/// The JDKs on this machine, without duplicates.
pub fn candidates() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut add = |home: PathBuf| {
        let real = std::fs::canonicalize(&home).unwrap_or(home);
        if is_java(&real) && !found.contains(&real) {
            found.push(real);
        }
    };
    if let Some(home) = std::env::var_os("JAVA_HOME").filter(|v| !v.is_empty()) {
        add(PathBuf::from(home));
    }
    if cfg!(target_os = "macos")
        && let Ok(out) = std::process::Command::new("/usr/libexec/java_home")
            .arg("-V")
            .output()
    {
        for home in parse_java_home_list(&String::from_utf8_lossy(&out.stderr)) {
            add(home);
        }
    }
    let java = if cfg!(windows) { "java.exe" } else { "java" };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(java);
            if let Ok(real) = std::fs::canonicalize(&candidate)
                && let Some(home) = real.parent().and_then(Path::parent)
            {
                add(home.to_path_buf());
            }
        }
    }
    found
}

/// Whether the build at `root` names its JDK itself (`org.gradle.java.home`).
pub fn named_by_build(root: &Path) -> bool {
    std::fs::read_to_string(root.join("gradle.properties")).is_ok_and(|text| {
        text.lines()
            .any(|line| line.trim_start().starts_with("org.gradle.java.home"))
    })
}

/// The newest of `candidates` (with their versions) that Gradle `version` runs on.
pub fn choose(version: &str, candidates: &[(PathBuf, u32)]) -> Result<PathBuf> {
    let (low, high) = (min_java(version), max_java(version));
    candidates
        .iter()
        .filter(|(_, java)| (low..=high).contains(java))
        .max_by_key(|(_, java)| *java)
        .map(|(home, _)| home.clone())
        .ok_or_else(|| {
            Error::new("gradle.no-compatible-jdk")
                .with("gradle", version)
                .with("min", low.to_string())
                .with("max", high.to_string())
        })
}

/// The Gradle version the wrapper of the build at `root` asks for.
pub fn wrapper_version(root: &Path) -> Option<String> {
    let text =
        std::fs::read_to_string(root.join("gradle/wrapper/gradle-wrapper.properties")).ok()?;
    crate::requirements::wrapper(&text).map(|(version, _)| version)
}

#[cfg(test)]
#[path = "jdk_test.rs"]
mod tests;
