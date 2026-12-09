//! The index of the artifacts on this machine: the local Maven repository (`~/.m2/repository`,
//! or the `localRepository` of `~/.m2/settings.xml`) and Gradle's module cache
//! (`~/.gradle/caches/modules-2/files-2.1`).
//!
//! In the Maven layout an artifact version is a folder `<group path>/<artifact>/<version>`
//! holding `<artifact>-<version>.pom` or `.jar`; Gradle keeps `<group>/<artifact>/<version>/<hash>/`
//! folders, one per file. Each version records its jar, sources jar and javadoc jar when they
//! are there. The index is kept in the plugin's data folder and built again when it is older
//! than [`MAX_AGE`] or asked to.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// How old an index may get before it is built again.
pub const MAX_AGE: Duration = Duration::from_secs(60 * 60);
/// How deep group folders go, at most.
const MAX_DEPTH: usize = 16;
/// The format of the kept index; another one is built again.
pub const FORMAT: u32 = 1;

/// The files of one version of an artifact.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jar: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sources: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub javadoc: Option<PathBuf>,
}

/// An artifact and its versions, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub group: String,
    pub artifact: String,
    pub versions: Vec<Version>,
}

/// The index and when it was built.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    pub format: u32,
    /// Seconds since the epoch.
    pub built: u64,
    pub artifacts: Vec<Artifact>,
}

/// The local Maven repository of the user whose home is `home`.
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

/// Gradle's module cache of the user whose home is `home`.
pub fn gradle_cache(home: &Path) -> PathBuf {
    home.join(".gradle/caches/modules-2/files-2.1")
}

type Versions = BTreeMap<(String, String), BTreeMap<String, Version>>;

fn note(found: &mut Versions, group: &str, artifact: &str, version: &str, file: &Path) {
    let Some(name) = file.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let Some(rest) = name
        .strip_prefix(artifact)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_prefix(version))
    else {
        return;
    };
    let entry = found
        .entry((group.to_string(), artifact.to_string()))
        .or_default()
        .entry(version.to_string())
        .or_insert_with(|| Version {
            version: version.to_string(),
            ..Version::default()
        });
    match rest {
        ".jar" => entry.jar = Some(file.to_path_buf()),
        "-sources.jar" => entry.sources = Some(file.to_path_buf()),
        "-javadoc.jar" => entry.javadoc = Some(file.to_path_buf()),
        // A version with only a POM still counts.
        _ => {}
    }
}

fn hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'))
}

/// Walks a Maven repository below `dir` (`parts` are the folders from the root).
fn walk_maven(dir: &Path, parts: &mut Vec<String>, found: &mut Versions) {
    if parts.len() > MAX_DEPTH {
        return;
    }
    let Ok(listing) = std::fs::read_dir(dir) else {
        return;
    };
    let mut folders = Vec::new();
    let mut files = Vec::new();
    for entry in listing.flatten() {
        let path = entry.path();
        if hidden(&path) {
            continue;
        }
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => folders.push(path),
            Ok(kind) if kind.is_file() => files.push(path),
            _ => {}
        }
    }
    // `<group…>/<artifact>/<version>/<artifact>-<version>.pom|.jar`
    if parts.len() >= 3 {
        let version = &parts[parts.len() - 1];
        let artifact = &parts[parts.len() - 2];
        let marker = |extension: &str| format!("{artifact}-{version}.{extension}");
        let is_version = files.iter().any(|file| {
            file.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name == marker("pom") || name == marker("jar"))
        });
        if is_version {
            let group = parts[..parts.len() - 2].join(".");
            for file in &files {
                note(found, &group, artifact, version, file);
            }
            return;
        }
    }
    for folder in folders {
        let Some(name) = folder.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        parts.push(name.to_string());
        walk_maven(&folder, parts, found);
        parts.pop();
    }
}

fn names(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(listing) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    listing
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Some((entry.file_name().to_str()?.to_string(), entry.path())))
        .filter(|(name, _)| !name.starts_with('.'))
        .collect()
}

/// Walks Gradle's cache: `<group>/<artifact>/<version>/<hash>/<file>`.
fn walk_gradle(root: &Path, found: &mut Versions) {
    for (group, group_dir) in names(root) {
        for (artifact, artifact_dir) in names(&group_dir) {
            for (version, version_dir) in names(&artifact_dir) {
                for (_, hash_dir) in names(&version_dir) {
                    let Ok(files) = std::fs::read_dir(&hash_dir) else {
                        continue;
                    };
                    for file in files.flatten() {
                        note(found, &group, &artifact, &version, &file.path());
                    }
                }
            }
        }
    }
}

/// Compares versions the way people read them: numbers as numbers, a release after its
/// pre-releases (`1.0-rc1` < `1.0`).
pub fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    fn parts(version: &str) -> (Vec<u64>, String) {
        let split = version
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(version.len());
        let numbers = version[..split]
            .split('.')
            .filter(|part| !part.is_empty())
            .map(|part| part.parse().unwrap_or(0))
            .collect();
        (
            numbers,
            version[split..]
                .trim_start_matches(['-', '.'])
                .to_ascii_lowercase(),
        )
    }
    let (left, left_rest) = parts(a);
    let (right, right_rest) = parts(b);
    let length = left.len().max(right.len());
    for i in 0..length {
        let (x, y) = (left.get(i).unwrap_or(&0), right.get(i).unwrap_or(&0));
        if x != y {
            return x.cmp(y);
        }
    }
    let release = |rest: &str| rest.is_empty() || rest == "final" || rest == "release";
    match (release(&left_rest), release(&right_rest)) {
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        _ => left_rest.cmp(&right_rest),
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// Builds the index of `maven` (a repository) and `gradle` (Gradle's cache).
pub fn build(maven: &Path, gradle: &Path) -> Index {
    let mut found = Versions::new();
    walk_maven(maven, &mut Vec::new(), &mut found);
    walk_gradle(gradle, &mut found);
    let artifacts = found
        .into_iter()
        .map(|((group, artifact), versions)| {
            let mut versions: Vec<Version> = versions.into_values().collect();
            versions.sort_by(|a, b| compare(&b.version, &a.version));
            Artifact {
                group,
                artifact,
                versions,
            }
        })
        .collect();
    Index {
        format: FORMAT,
        built: now(),
        artifacts,
    }
}

impl Index {
    /// Whether it is too old to use.
    pub fn stale(&self) -> bool {
        self.format != FORMAT || now().saturating_sub(self.built) > MAX_AGE.as_secs()
    }

    /// The kept index at `file`, if it can be read.
    pub fn load(file: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(file).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Keeps it at `file`.
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string(self).map_err(std::io::Error::other)?;
        let temporary = file.with_extension("tmp");
        std::fs::write(&temporary, text)?;
        std::fs::rename(&temporary, file)
    }

    /// The artifact `group:artifact`.
    pub fn get(&self, group: &str, artifact: &str) -> Option<&Artifact> {
        self.artifacts
            .binary_search_by(|a| (a.group.as_str(), a.artifact.as_str()).cmp(&(group, artifact)))
            .ok()
            .map(|at| &self.artifacts[at])
    }

    /// The artifacts whose `group:artifact` holds every word of `text`, best first: an
    /// artifact named by the text, then starting with it, then the rest; at most `limit`.
    pub fn search(&self, text: &str, limit: usize) -> Vec<&Artifact> {
        let words: Vec<String> = text
            .split(|c: char| c.is_whitespace() || c == ':')
            .filter(|word| !word.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<(u8, &Artifact)> = self
            .artifacts
            .iter()
            .filter_map(|artifact| {
                let name = artifact.artifact.to_ascii_lowercase();
                let full = format!("{}:{name}", artifact.group.to_ascii_lowercase());
                if !words.iter().all(|word| full.contains(word.as_str())) {
                    return None;
                }
                let last = words.last().map(String::as_str).unwrap_or_default();
                let rank = if name == last {
                    0
                } else if name.starts_with(last) {
                    1
                } else if name.contains(last) {
                    2
                } else {
                    3
                };
                Some((rank, artifact))
            })
            .collect();
        hits.sort_by(|(a_rank, a), (b_rank, b)| {
            a_rank
                .cmp(b_rank)
                .then_with(|| a.artifact.len().cmp(&b.artifact.len()))
                .then_with(|| (&a.group, &a.artifact).cmp(&(&b.group, &b.artifact)))
        });
        hits.into_iter()
            .take(limit)
            .map(|(_, artifact)| artifact)
            .collect()
    }
}

#[cfg(test)]
#[path = "index_test.rs"]
mod tests;
