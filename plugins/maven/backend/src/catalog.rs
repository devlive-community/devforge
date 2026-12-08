//! The Maven releases that can be downloaded, from Maven Central.
//!
//! The releases are the versions `maven-metadata.xml` lists for `apache-maven`, from 3.5.3 on
//! (the oldest whose SHA-512 checksum is published). Pre-releases are offered only when newer
//! than every release, so Maven 4's release candidates show until 4.0.0 is out. There is one
//! vendor, Apache, and one package per version, for every machine.
//!
//! A download's checksum is the `.sha512` file next to it on Maven Central or, for releases
//! published before Central kept one, the Apache archive's.
//!
//! Errors: `maven.catalog-invalid` (`reason`) and `maven.catalog-unreachable` (`status`) when
//! the list cannot be read, `maven.checksum-unavailable` (`version`), and those of fetching.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};

/// Where Maven's distributions are published.
pub const CENTRAL: &str = "https://repo.maven.apache.org/maven2/org/apache/maven/apache-maven";
/// Where older releases' checksums are kept.
pub const ARCHIVE: &str = "https://archive.apache.org/dist/maven";
/// How long an answer is reused.
pub const KEEP: Duration = Duration::from_secs(10 * 60);
/// The oldest release offered.
const OLDEST: [u64; 3] = [3, 5, 3];

/// The one vendor.
pub const VENDOR: &str = "apache";
pub const VENDOR_NAME: &str = "Apache Maven";

/// What to list: a version (`3`, `3.9`, `3.9.9`) or all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Query {
    /// Only `apache` lists anything; empty for all.
    pub vendors: Vec<String>,
    pub version: Option<String>,
}

/// A release, in the toolchains plugin's shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    pub id: String,
    pub vendor: &'static str,
    pub vendor_name: &'static str,
    pub version: String,
    pub arch: &'static str,
    pub early_access: bool,
}

/// A major version offered for choosing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Major {
    pub major: u64,
    /// Only pre-releases of it so far.
    pub early_access: bool,
}

/// Where a release is downloaded from, and its checksum.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolved {
    pub url: String,
    pub filename: String,
    pub checksum_type: &'static str,
    pub checksum: String,
}

/// A Maven version: its numbers and, for a pre-release, its label (`rc-4`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub text: String,
    pub numbers: Vec<u64>,
    pub pre: Option<String>,
}

impl Version {
    /// `3.9.9` or `4.0.0-rc-4`; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre.to_string())),
            None => (text, None),
        };
        let numbers = core
            .split('.')
            .map(|part| part.parse::<u64>().ok())
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            text: text.to_string(),
            numbers,
            pre: pre.filter(|p| !p.is_empty()),
        })
    }

    pub fn major(&self) -> u64 {
        self.numbers[0]
    }

    fn number(&self, index: usize) -> u64 {
        self.numbers.get(index).copied().unwrap_or(0)
    }

    /// Whether its numbers start with `prefix`'s (`3.9` covers `3.9.9`).
    pub fn starts_with(&self, prefix: &Version) -> bool {
        prefix
            .numbers
            .iter()
            .enumerate()
            .all(|(index, n)| self.number(index) == *n)
            && (prefix.pre.is_none() || prefix.pre == self.pre)
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let len = self.numbers.len().max(other.numbers.len());
        (0..len)
            .map(|i| self.number(i).cmp(&other.number(i)))
            .find(|o| o.is_ne())
            .unwrap_or(Ordering::Equal)
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_labels(a, b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Labels compare part by part: numbers by value, words by text (`alpha` < `beta` < `rc`).
fn compare_labels(a: &str, b: &str) -> Ordering {
    let mut left = a.split(['.', '-']);
    let mut right = b.split(['.', '-']);
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    _ => x.cmp(y),
                };
                if order.is_ne() {
                    return order;
                }
            }
        }
    }
}

/// The list of releases.
pub fn metadata_url() -> String {
    format!("{CENTRAL}/maven-metadata.xml")
}

/// The versions offered, newest first: releases from [`OLDEST`] on, and the pre-releases newer
/// than every release.
pub fn parse_versions(xml: &str) -> Result<Vec<Version>> {
    let invalid = |reason: &str| Error::new("maven.catalog-invalid").with("reason", reason);
    if !xml.contains("<versions>") {
        return Err(invalid("no <versions>"));
    }
    let oldest = Version {
        text: String::new(),
        numbers: OLDEST.to_vec(),
        pre: None,
    };
    let mut all: Vec<Version> = xml
        .split("<version>")
        .skip(1)
        .filter_map(|rest| Version::parse(rest.split("</version>").next()?))
        .filter(|version| *version >= oldest)
        .collect();
    all.sort_by(|a, b| b.cmp(a));
    all.dedup();
    let newest_release = all.iter().find(|v| v.pre.is_none()).cloned();
    all.retain(|v| v.pre.is_none() || newest_release.as_ref().is_none_or(|r| v > r));
    if all.is_empty() {
        return Err(invalid("no versions"));
    }
    Ok(all)
}

/// The major versions, newest first.
pub fn majors(versions: &[Version]) -> Vec<Major> {
    let mut out: Vec<Major> = Vec::new();
    for version in versions {
        let release = version.pre.is_none();
        match out.iter_mut().find(|m| m.major == version.major()) {
            Some(major) => major.early_access &= !release,
            None => out.push(Major {
                major: version.major(),
                early_access: !release,
            }),
        }
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.major));
    out
}

/// The packages `query` asks for: releases first, each newest first.
pub fn packages(versions: &[Version], query: &Query) -> Vec<Package> {
    if !query.vendors.is_empty() && !query.vendors.iter().any(|v| v == VENDOR) {
        return Vec::new();
    }
    let prefix = query.version.as_deref().and_then(Version::parse);
    let mut chosen: Vec<&Version> = versions
        .iter()
        .filter(|v| prefix.as_ref().is_none_or(|p| v.starts_with(p)))
        .collect();
    chosen.sort_by(|a, b| a.pre.is_some().cmp(&b.pre.is_some()).then_with(|| b.cmp(a)));
    chosen
        .into_iter()
        .map(|version| Package {
            id: version.text.clone(),
            vendor: VENDOR,
            vendor_name: VENDOR_NAME,
            version: version.text.clone(),
            arch: "any",
            early_access: version.pre.is_some(),
        })
        .collect()
}

/// The archive's file name for `version`: a zip on Windows, else a tarball.
pub fn filename(version: &str, windows: bool) -> String {
    let extension = if windows { "zip" } else { "tar.gz" };
    format!("apache-maven-{version}-bin.{extension}")
}

/// Where `filename` of `version` is downloaded from.
pub fn download_url(version: &str, filename: &str) -> String {
    format!("{CENTRAL}/{version}/{filename}")
}

/// The checksum files of `filename`, in the order they are tried.
pub fn checksum_urls(version: &Version, filename: &str) -> [String; 2] {
    [
        format!("{}.sha512", download_url(&version.text, filename)),
        format!(
            "{ARCHIVE}/maven-{}/{}/binaries/{filename}.sha512",
            version.major(),
            version.text
        ),
    ]
}

/// The SHA-512 a `.sha512` file holds: its first word, when it is 128 hex digits.
pub fn parse_sha512(text: &str) -> Option<String> {
    let word = text.split_whitespace().next()?;
    (word.len() == 128 && word.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| word.to_ascii_lowercase())
}

/// Where release `id` is downloaded from, with its checksum read through `fetch` (which answers
/// `None` for a file that is not there).
pub fn resolve(
    id: &str,
    windows: bool,
    mut fetch: impl FnMut(&str) -> Result<Option<String>>,
) -> Result<Resolved> {
    let version =
        Version::parse(id).ok_or_else(|| Error::new("maven.package-unknown").with("id", id))?;
    let filename = filename(&version.text, windows);
    for url in checksum_urls(&version, &filename) {
        if let Some(checksum) = fetch(&url)?.as_deref().and_then(parse_sha512) {
            return Ok(Resolved {
                url: download_url(&version.text, &filename),
                filename,
                checksum_type: "sha512",
                checksum,
            });
        }
    }
    Err(Error::new("maven.checksum-unavailable").with("version", version.text))
}

/// Answers kept for [`KEEP`].
#[derive(Debug, Default)]
pub struct Cache {
    answers: HashMap<String, (Instant, String)>,
}

impl Cache {
    /// The answer for `url`, read with `fetch` unless one younger than [`KEEP`] is kept.
    pub fn get(&mut self, url: &str, fetch: impl FnOnce(&str) -> Result<String>) -> Result<String> {
        if let Some((at, text)) = self.answers.get(url)
            && at.elapsed() < KEEP
        {
            return Ok(text.clone());
        }
        let text = fetch(url)?;
        self.answers
            .insert(url.to_string(), (Instant::now(), text.clone()));
        Ok(text)
    }
}

/// The vendors offered, for choosing.
pub fn vendors() -> Vec<BTreeMap<&'static str, &'static str>> {
    vec![BTreeMap::from([("id", VENDOR), ("name", VENDOR_NAME)])]
}

#[cfg(test)]
#[path = "catalog_test.rs"]
mod tests;
