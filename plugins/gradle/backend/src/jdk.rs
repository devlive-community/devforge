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

/// The JDK the build at `root` names itself (`org.gradle.java.home` in its
/// `gradle.properties`), as written there.
pub fn named_by_build(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join("gradle.properties")).ok()?;
    text.lines().find_map(|line| {
        let line = line.trim_start();
        let rest = line.strip_prefix("org.gradle.java.home")?;
        let rest = rest.trim_start();
        let value = rest
            .strip_prefix('=')
            .or_else(|| rest.strip_prefix(':'))
            .unwrap_or(rest);
        Some(unescape(value.trim()))
    })
}

/// A properties file's value with its escapes taken out (`C\:\\jdk` is `C:\jdk`).
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Why a build cannot be imported with what this machine has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// No wrapper, and no Gradle installed.
    NoGradle,
    /// No JDK here that Gradle `gradle` runs on (`min` to `max`).
    NoJdk { gradle: String, min: u32, max: u32 },
    /// The build's `org.gradle.java.home` is no JDK.
    NamedMissing { path: String },
    /// The build's `org.gradle.java.home` is a JDK `java` that Gradle `gradle` does not run on.
    NamedIncompatible {
        path: String,
        java: u32,
        gradle: String,
        min: u32,
        max: u32,
    },
}

/// The JDK to run Gradle `version` on for the build at `root`: `None` when the build names
/// its own (and Gradle runs on it), else `preferred` (the project's JDK) when Gradle runs on
/// it, else the newest of `candidates` (with their versions) that it runs on.
pub fn java_for(
    root: &Path,
    version: &str,
    candidates: &[(PathBuf, u32)],
    preferred: Option<&Path>,
) -> std::result::Result<Option<PathBuf>, Problem> {
    let (low, high) = (min_java(version), max_java(version));
    if let Some(path) = named_by_build(root) {
        let home = PathBuf::from(&path);
        let Some(java) = is_java(&home).then(|| java_version(&home)).flatten() else {
            return Err(Problem::NamedMissing { path });
        };
        if !(low..=high).contains(&java) {
            return Err(Problem::NamedIncompatible {
                path,
                java,
                gradle: version.to_string(),
                min: low,
                max: high,
            });
        }
        return Ok(None);
    }
    let fits = |java: &u32| (low..=high).contains(java);
    if let Some(preferred) = preferred
        && let Some((home, _)) = candidates
            .iter()
            .find(|(home, java)| same_folder(home, preferred) && fits(java))
    {
        return Ok(Some(home.clone()));
    }
    candidates
        .iter()
        .filter(|(_, java)| fits(java))
        .max_by_key(|(_, java)| *java)
        .map(|(home, _)| Some(home.clone()))
        .ok_or(Problem::NoJdk {
            gradle: version.to_string(),
            min: low,
            max: high,
        })
}

fn same_folder(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    real(a) == real(b)
}

/// The JDKs of `found` and of `more` (such as those the toolchains plugin knows) with their
/// versions, each folder once.
pub fn with_versions(found: Vec<PathBuf>, more: Vec<PathBuf>) -> Vec<(PathBuf, u32)> {
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut out = Vec::new();
    for home in found.into_iter().chain(more) {
        let real = std::fs::canonicalize(&home).unwrap_or(home);
        if seen.contains(&real) || !is_java(&real) {
            continue;
        }
        seen.push(real.clone());
        if let Some(java) = java_version(&real) {
            out.push((real, java));
        }
    }
    out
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
