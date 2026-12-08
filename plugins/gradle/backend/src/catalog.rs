//! The Gradle releases that can be downloaded, from services.gradle.org.
//!
//! The releases are those `versions/all` lists from 4.0 on, without snapshots, nightlies and
//! broken ones. Pre-releases (release candidates and milestones) are offered only when newer
//! than every release, so the next version's candidates show until it is out. There is one
//! vendor, Gradle, and one package per version, for every machine: the `-bin` distribution,
//! whose SHA-256 the list carries.
//!
//! Errors: `gradle.catalog-invalid` (`reason`) and `gradle.catalog-unreachable` (`status`) when
//! the list cannot be read, `gradle.package-unknown` (`id`), and those of fetching.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};

/// The list of every Gradle version.
pub const VERSIONS_URL: &str = "https://services.gradle.org/versions/all";
/// How long an answer is reused.
pub const KEEP: Duration = Duration::from_secs(10 * 60);
/// The oldest release offered.
const OLDEST: [u64; 2] = [4, 0];

/// The one vendor.
pub const VENDOR: &str = "gradle";
pub const VENDOR_NAME: &str = "Gradle";

/// What to list: a version (`8`, `8.14`, `8.14.2`) or all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Query {
    /// Only `gradle` lists anything; empty for all.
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

/// A release as the list gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub download_url: String,
    /// SHA-256, lowercase hex.
    pub checksum: String,
}

/// An entry of `versions/all`; only what is used.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    version: String,
    #[serde(default)]
    snapshot: bool,
    #[serde(default)]
    nightly: bool,
    #[serde(default)]
    release_nightly: bool,
    #[serde(default)]
    broken: bool,
    #[serde(default)]
    download_url: String,
    #[serde(default)]
    checksum: String,
}

/// A Gradle version: its numbers and, for a pre-release, its label (`rc-1`, `milestone-2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub text: String,
    pub numbers: Vec<u64>,
    pub pre: Option<String>,
}

impl Version {
    /// `8.10`, `8.14.2` or `9.9.0-rc-1`; `None` for anything else.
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

    /// Whether its numbers start with `prefix`'s (`8.14` covers `8.14.2`).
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

/// Labels compare part by part: numbers by value, words by text (`milestone` < `rc`).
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

/// The releases offered, newest first: releases from [`OLDEST`] on, and the pre-releases newer
/// than every release.
pub fn parse_releases(json: &str) -> Result<Vec<Release>> {
    let invalid = |reason: String| Error::new("gradle.catalog-invalid").with("reason", reason);
    let entries: Vec<Entry> = serde_json::from_str(json).map_err(|e| invalid(e.to_string()))?;
    let oldest = Version {
        text: String::new(),
        numbers: OLDEST.to_vec(),
        pre: None,
    };
    let mut all: Vec<Release> = entries
        .into_iter()
        .filter(|e| !(e.snapshot || e.nightly || e.release_nightly || e.broken))
        .filter_map(|e| {
            let version = Version::parse(&e.version)?;
            let checksum = e.checksum.to_ascii_lowercase();
            let valid = checksum.len() == 64 && checksum.bytes().all(|b| b.is_ascii_hexdigit());
            (valid && version >= oldest && e.download_url.starts_with("https://")).then_some(
                Release {
                    version,
                    download_url: e.download_url,
                    checksum,
                },
            )
        })
        .collect();
    all.sort_by(|a, b| b.version.cmp(&a.version));
    all.dedup_by(|a, b| a.version == b.version);
    let newest_release = all
        .iter()
        .find(|r| r.version.pre.is_none())
        .map(|r| r.version.clone());
    all.retain(|r| {
        r.version.pre.is_none() || newest_release.as_ref().is_none_or(|n| r.version > *n)
    });
    if all.is_empty() {
        return Err(invalid("no versions".into()));
    }
    Ok(all)
}

/// The major versions, newest first.
pub fn majors(releases: &[Release]) -> Vec<Major> {
    let mut out: Vec<Major> = Vec::new();
    for release in releases {
        let version = &release.version;
        let final_release = version.pre.is_none();
        match out.iter_mut().find(|m| m.major == version.major()) {
            Some(major) => major.early_access &= !final_release,
            None => out.push(Major {
                major: version.major(),
                early_access: !final_release,
            }),
        }
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.major));
    out
}

/// The packages `query` asks for: releases first, each newest first.
pub fn packages(releases: &[Release], query: &Query) -> Vec<Package> {
    if !query.vendors.is_empty() && !query.vendors.iter().any(|v| v == VENDOR) {
        return Vec::new();
    }
    let prefix = query.version.as_deref().and_then(Version::parse);
    let mut chosen: Vec<&Version> = releases
        .iter()
        .map(|r| &r.version)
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

/// Where release `id` is downloaded from, and its checksum.
pub fn resolve(releases: &[Release], id: &str) -> Result<Resolved> {
    let release = releases
        .iter()
        .find(|r| r.version.text == id)
        .ok_or_else(|| Error::new("gradle.package-unknown").with("id", id))?;
    let filename = release
        .download_url
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string();
    Ok(Resolved {
        url: release.download_url.clone(),
        filename,
        checksum_type: "sha256",
        checksum: release.checksum.clone(),
    })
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
