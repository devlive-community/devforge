//! The newest version of an artifact, by the list Maven Central keeps of its versions.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::index::compare;

/// A version a build file writes down at `start..end` (bytes), and what it is the version of.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Declared {
    pub group: String,
    pub artifact: String,
    pub version: String,
    pub path: PathBuf,
    pub start: usize,
    pub end: usize,
}

/// Those of `declared` that `versions` (by group and artifact) has a newer version for, each
/// place once: a version several artifacts share goes no further than all of them have.
pub fn updates(
    root: &Path,
    declared: &[Declared],
    versions: &BTreeMap<(String, String), Vec<String>>,
) -> Vec<Value> {
    let mut places: BTreeMap<(&Path, usize), Vec<&Declared>> = BTreeMap::new();
    for one in declared {
        places.entry((&one.path, one.start)).or_default().push(one);
    }
    let update = |((path, start), sharing): ((&Path, usize), Vec<&Declared>)| {
        let mut latest: Option<String> = None;
        let mut names: Vec<String> = Vec::new();
        for one in &sharing {
            let known = versions.get(&(one.group.clone(), one.artifact.clone()));
            // What Central does not know cannot hold the others back.
            let Some(known) = known.filter(|known| !known.is_empty()) else {
                continue;
            };
            let newer = newest(&one.version, known)?;
            if latest
                .as_ref()
                .is_none_or(|l| compare(&newer, l) == Ordering::Less)
            {
                latest = Some(newer);
            }
            let name = format!("{}:{}", one.group, one.artifact);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let file = path.strip_prefix(root).unwrap_or(path);
        Some(json!({
            "names": names,
            "version": sharing[0].version,
            "latest": latest?,
            "path": path,
            "file": file,
            "start": start,
            "end": sharing[0].end,
        }))
    };
    places.into_iter().filter_map(update).collect()
}

/// Where Maven Central lists an artifact's versions.
pub fn metadata_url(group: &str, artifact: &str) -> String {
    format!(
        "https://repo.maven.apache.org/maven2/{}/{artifact}/maven-metadata.xml",
        group.replace('.', "/")
    )
}

/// The versions in a `maven-metadata.xml`.
pub fn versions(metadata: &str) -> Vec<String> {
    metadata
        .split("<version>")
        .skip(1)
        .filter_map(|rest| rest.split_once("</version>"))
        .map(|(version, _)| version.trim().to_string())
        .filter(|version| !version.is_empty())
        .collect()
}

/// What follows a version's numbers, in lower case: `rc1` of `1.0-RC1`.
fn qualifier(version: &str) -> String {
    let at = version
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(version.len());
    version[at..]
        .trim_start_matches(['-', '.', '+'])
        .to_ascii_lowercase()
}

fn is_release(qualifier: &str) -> bool {
    matches!(qualifier, "" | "final" | "release" | "ga")
}

/// Whether a qualifier names a version made before a release, not a variant such as `jre`.
fn is_early(qualifier: &str) -> bool {
    const EARLY: &[&str] = &[
        "alpha",
        "beta",
        "cr",
        "dev",
        "ea",
        "incubating",
        "m",
        "milestone",
        "pre",
        "preview",
        "rc",
        "snapshot",
    ];
    qualifier
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|word| EARLY.contains(&word))
}

/// Whether a version is a date, as some artifacts were once numbered (`20040616`).
fn is_date(version: &str) -> bool {
    version.bytes().take_while(u8::is_ascii_digit).count() >= 6
}

/// The newest of `versions` for one who uses `current`; none when that is `current`. A version
/// made before a release is offered only to one who uses such a version, and a variant only to
/// one who uses it.
pub fn newest(current: &str, versions: &[String]) -> Option<String> {
    let used = qualifier(current);
    let fits = |version: &str| {
        let other = qualifier(version);
        if is_date(version) && !is_date(current) || other.contains("snapshot") {
            return false;
        }
        is_release(&other) || other == used || is_early(&used) && is_early(&other)
    };
    versions
        .iter()
        .filter(|version| fits(version) && compare(version, current) == Ordering::Greater)
        .max_by(|a, b| compare(a, b))
        .cloned()
}

#[cfg(test)]
#[path = "latest_test.rs"]
mod tests;
