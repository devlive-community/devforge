//! Java runtimes already on this machine that the plugin may run on instead of downloading its
//! own: a JDK (see [`is_jdk`]) of [`FEATURE`] or later, found where installers and version managers put
//! them, recognised by its `release` file.
//!
//! Looked for in `JAVA_HOME`; on macOS `/Library/Java/JavaVirtualMachines` and
//! `~/Library/Java/JavaVirtualMachines` (homes in `Contents/Home`); on Linux `/usr/lib/jvm`,
//! `/usr/java`, `/opt/java`, `/opt/jdk`; on Windows the vendors' folders under `Program Files`;
//! everywhere `~/.sdkman/candidates/java`, `~/.jdks` and `~/.asdf/installs/java`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::adoptium::FEATURE;
use crate::runtime::{JAVA, Runtime, is_jdk};

/// A Java runtime on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalJava {
    pub home: PathBuf,
    pub java: PathBuf,
    /// `JAVA_VERSION` of its `release` file: `25.0.4`.
    pub version: String,
    /// Its Java version: 25.
    pub feature: u32,
    /// What the user knows it as: `GraalVM`, `Eclipse Adoptium`…
    pub product: String,
}

impl LocalJava {
    /// How it is shown: `GraalVM 25`.
    pub fn label(&self) -> String {
        format!("{} {}", self.product, self.feature)
    }

    /// As the runtime the plugin runs on.
    pub fn runtime(&self) -> Runtime {
        Runtime {
            name: self.label(),
            version: self.version.clone(),
            home: self.home.clone(),
            java: self.java.clone(),
        }
    }
}

/// The values of a `release` file (`KEY="value"` lines).
fn release_values(home: &Path) -> Option<BTreeMap<String, String>> {
    let text = fs::read_to_string(home.join("release")).ok()?;
    Some(
        text.lines()
            .filter_map(|line| {
                let (key, value) = line.split_once('=')?;
                Some((
                    key.trim().to_string(),
                    value.trim().trim_matches('"').to_string(),
                ))
            })
            .collect(),
    )
}

/// The Java version `version` names: `25.0.4` → 25, `1.8.0_202` → 8.
pub fn feature_of(version: &str) -> Option<u32> {
    let mut parts = version.split(|c: char| !c.is_ascii_digit());
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        return parts.next()?.parse().ok();
    }
    Some(first)
}

/// The runtime whose home is `home` (or `home/Contents/Home`), when it is a JDK with a `java`
/// launcher and is of [`FEATURE`] or later.
pub fn inspect(home: &Path) -> Option<LocalJava> {
    let bundle = home.join("Contents").join("Home");
    let home = if bundle.join("release").is_file() {
        bundle
    } else {
        home.to_path_buf()
    };
    let values = release_values(&home)?;
    let version = values.get("JAVA_VERSION")?.clone();
    let feature = feature_of(&version)?;
    let java = home.join("bin").join(JAVA);
    if feature < FEATURE || !java.is_file() || !is_jdk(&home) {
        return None;
    }
    let product = if values.contains_key("GRAALVM_VERSION") {
        "GraalVM".to_string()
    } else {
        values
            .get("IMPLEMENTOR")
            .filter(|name| !name.is_empty())
            .cloned()
            .unwrap_or_else(|| "Java".to_string())
    };
    Some(LocalJava {
        home,
        java,
        version,
        feature,
        product,
    })
}

/// The folders holding one runtime per subfolder, for this machine.
fn parents(user: Option<&Path>) -> Vec<PathBuf> {
    let mut parents: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        parents.push("/Library/Java/JavaVirtualMachines".into());
        if let Some(user) = user {
            parents.push(user.join("Library/Java/JavaVirtualMachines"));
        }
    } else if cfg!(windows) {
        for base in ["C:\\Program Files", "C:\\Program Files (x86)"] {
            for vendor in [
                "Java",
                "Eclipse Adoptium",
                "Microsoft",
                "Zulu",
                "Amazon Corretto",
                "BellSoft",
                "GraalVM",
            ] {
                parents.push(Path::new(base).join(vendor));
            }
        }
    } else {
        for dir in ["/usr/lib/jvm", "/usr/java", "/opt/java", "/opt/jdk"] {
            parents.push(dir.into());
        }
    }
    if let Some(user) = user {
        parents.push(user.join(".sdkman/candidates/java"));
        parents.push(user.join(".jdks"));
        parents.push(user.join(".asdf/installs/java"));
    }
    parents
}

/// The runtimes found in `homes` and in the subfolders of `parents`: the newest first, each
/// home once.
pub fn find_in(homes: &[PathBuf], parents: &[PathBuf]) -> Vec<LocalJava> {
    let mut candidates: Vec<PathBuf> = homes.to_vec();
    for parent in parents {
        let Ok(entries) = fs::read_dir(parent) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        children.sort();
        candidates.extend(children);
    }
    let mut found: Vec<LocalJava> = Vec::new();
    for candidate in candidates {
        let Some(java) = inspect(&candidate) else {
            continue;
        };
        let same = |other: &LocalJava| {
            fs::canonicalize(&other.home).ok() == fs::canonicalize(&java.home).ok()
        };
        if !found.iter().any(same) {
            found.push(java);
        }
    }
    found.sort_by(|a, b| {
        b.feature
            .cmp(&a.feature)
            .then_with(|| compare_versions(&b.version, &a.version))
    });
    found
}

/// Orders `25.0.10` after `25.0.4`.
fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let numbers = |v: &str| -> Vec<u64> {
        v.split(|c: char| !c.is_ascii_digit())
            .filter_map(|part| part.parse().ok())
            .collect()
    };
    numbers(a).cmp(&numbers(b))
}

/// The runtimes on this machine, the newest first.
pub fn find() -> Vec<LocalJava> {
    let user =
        std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let homes: Vec<PathBuf> = std::env::var_os("JAVA_HOME")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    find_in(&homes, &parents(user.as_deref()))
}

#[cfg(test)]
#[path = "local_test.rs"]
mod tests;
