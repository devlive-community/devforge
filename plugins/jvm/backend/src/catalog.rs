//! The JDKs that can be downloaded, from the Foojay Disco API: vendors, the Java versions they
//! ship, and the packages for this machine.
//!
//! Vendors are named as the toolchains plugin and [`crate::release::vendor`] name them; the
//! table below maps them to the catalog's own names. Only the vendors listed here are offered.
//! Answers are kept for [`KEEP`] so browsing filters does not ask again and again.
//!
//! Errors: `jdk.catalog-invalid` (`reason`) when the catalog answers something unreadable,
//! `jdk.package-unknown` (`id`), and those of fetching (`net.*`, `download.*`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::release::normalize_version;

/// The catalog's address.
pub const API: &str = "https://api.foojay.io/disco/v3.0";
/// How long an answer is reused.
pub const KEEP: Duration = Duration::from_secs(10 * 60);

/// A vendor offered for download: our name, the catalog's name, and how it is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vendor {
    pub id: &'static str,
    pub catalog: &'static str,
    pub name: &'static str,
}

/// The vendors offered, in the order they are shown.
pub const VENDORS: &[Vendor] = &[
    Vendor {
        id: "temurin",
        catalog: "temurin",
        name: "Eclipse Temurin",
    },
    Vendor {
        id: "zulu",
        catalog: "zulu",
        name: "Azul Zulu",
    },
    Vendor {
        id: "corretto",
        catalog: "corretto",
        name: "Amazon Corretto",
    },
    Vendor {
        id: "liberica",
        catalog: "liberica",
        name: "BellSoft Liberica",
    },
    Vendor {
        id: "microsoft",
        catalog: "microsoft",
        name: "Microsoft Build of OpenJDK",
    },
    Vendor {
        id: "sapmachine",
        catalog: "sap_machine",
        name: "SapMachine",
    },
    Vendor {
        id: "semeru",
        catalog: "semeru",
        name: "IBM Semeru",
    },
    Vendor {
        id: "oracle",
        catalog: "oracle",
        name: "Oracle JDK",
    },
    Vendor {
        id: "oracle-openjdk",
        catalog: "oracle_open_jdk",
        name: "Oracle OpenJDK",
    },
    Vendor {
        id: "graalvm-ce",
        catalog: "graalvm_community",
        name: "GraalVM Community",
    },
    Vendor {
        id: "oracle-graalvm",
        catalog: "graalvm",
        name: "Oracle GraalVM",
    },
    Vendor {
        id: "dragonwell",
        catalog: "dragonwell",
        name: "Alibaba Dragonwell",
    },
    Vendor {
        id: "kona",
        catalog: "kona",
        name: "Tencent Kona",
    },
    Vendor {
        id: "redhat",
        catalog: "redhat",
        name: "Red Hat build of OpenJDK",
    },
    Vendor {
        id: "jbr",
        catalog: "jetbrains", // df-allow: forbidden-words the catalog's name for this vendor
        name: "JBR",
    },
];

fn vendor_by_id(id: &str) -> Option<&'static Vendor> {
    VENDORS.iter().find(|v| v.id == id)
}

fn vendor_by_catalog(name: &str) -> Option<&'static Vendor> {
    VENDORS.iter().find(|v| v.catalog == name)
}

/// What to list. Everything is optional; the defaults are this machine's packages of the
/// latest release of every Java version, from every vendor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Query {
    /// Our vendor names; empty for all.
    pub vendors: Vec<String>,
    /// A Java version (`21`) or a more precise one (`21.0.5`).
    pub version: Option<String>,
    /// Long-term support releases only.
    pub lts_only: bool,
    /// Early-access builds instead of releases.
    pub early_access: bool,
    /// `jdk` (default) or `jre`.
    pub package_type: Option<String>,
    /// Only builds with (`true`) or without (`false`) JavaFX.
    pub javafx: Option<bool>,
    /// Every build, not only the latest of each version.
    pub all_builds: bool,
    /// Another machine's: `x64`, `aarch64`…
    pub arch: Option<String>,
    /// Another machine's: `macos`, `linux`, `windows`.
    pub os: Option<String>,
}

/// The machine a package is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub os: String,
    pub arch: String,
}

impl Machine {
    pub fn current() -> Self {
        let os = match std::env::consts::OS {
            "macos" => "macos",
            "windows" => "windows",
            _ => "linux",
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "arm" => "arm32",
            other => other,
        };
        Self {
            os: os.into(),
            arch: arch.into(),
        }
    }
}

/// One downloadable package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Package {
    /// The catalog's id, for [`resolve_url`].
    pub id: String,
    pub vendor: String,
    pub vendor_name: String,
    pub version: String,
    pub major: u32,
    /// `lts`, `mts` or `sts`.
    pub support: String,
    pub early_access: bool,
    pub os: String,
    pub arch: String,
    pub package_type: String,
    pub archive: String,
    pub filename: String,
    pub size: u64,
    /// The vendor's terms allow production use without a paid license.
    pub free_for_production: bool,
    pub features: Vec<String>,
}

/// A Java version that can be chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Major {
    pub major: u32,
    pub support: String,
    pub early_access: bool,
}

/// Where a package is downloaded from and how it is checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolved {
    pub id: String,
    pub filename: String,
    pub url: String,
    /// `sha256`, `sha512`…, with `checksum`; or only `checksumUrl` when the catalog has none.
    pub checksum_type: Option<String>,
    pub checksum: Option<String>,
    pub checksum_url: Option<String>,
    pub signature_url: Option<String>,
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::new("jdk.catalog-invalid").with("reason", reason.into())
}

/// The catalog's `result` list.
fn results(text: &str) -> Result<Vec<Value>> {
    let value: Value = serde_json::from_str(text).map_err(|e| invalid(e.to_string()))?;
    match value.get("result") {
        Some(Value::Array(items)) => Ok(items.clone()),
        _ => Err(invalid("no result list")),
    }
}

/// The address listing the packages `query` asks for on `machine`.
pub fn packages_url(query: &Query, machine: &Machine) -> String {
    let os = query.os.clone().unwrap_or_else(|| machine.os.clone());
    let arch = query.arch.clone().unwrap_or_else(|| machine.arch.clone());
    let mut params: Vec<(&str, String)> = Vec::new();
    let vendors: Vec<&Vendor> = if query.vendors.is_empty() {
        VENDORS.iter().collect()
    } else {
        query
            .vendors
            .iter()
            .filter_map(|id| vendor_by_id(id))
            .collect()
    };
    for vendor in vendors {
        params.push(("distribution", vendor.catalog.to_string()));
    }
    if let Some(version) = query.version.as_ref().filter(|v| !v.trim().is_empty()) {
        params.push(("version", version.trim().to_string()));
    }
    params.push(("operating_system", os.clone()));
    params.push(("architecture", arch));
    params.push((
        "archive_type",
        if os == "windows" { "zip" } else { "tar.gz" }.to_string(),
    ));
    if os == "linux" {
        params.push(("lib_c_type", "glibc".into()));
    }
    params.push((
        "package_type",
        query.package_type.clone().unwrap_or_else(|| "jdk".into()),
    ));
    params.push((
        "release_status",
        if query.early_access { "ea" } else { "ga" }.into(),
    ));
    if let Some(javafx) = query.javafx {
        params.push(("javafx_bundled", javafx.to_string()));
    }
    if !query.all_builds {
        params.push(("latest", "available".into()));
    }
    let query_string: Vec<String> = params
        .into_iter()
        .map(|(key, value)| format!("{key}={}", encode(&value)))
        .collect();
    format!("{API}/packages?{}", query_string.join("&"))
}

/// Percent-encodes what is not safe in a query value.
fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[derive(Debug, Deserialize)]
struct RawPackage {
    id: String,
    distribution: String,
    java_version: String,
    major_version: u32,
    #[serde(default)]
    term_of_support: String,
    #[serde(default)]
    release_status: String,
    operating_system: String,
    architecture: String,
    package_type: String,
    archive_type: String,
    filename: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    javafx_bundled: bool,
    #[serde(default)]
    free_use_in_production: bool,
    #[serde(default)]
    directly_downloadable: bool,
    #[serde(default)]
    feature: Vec<Value>,
}

/// Our names for the catalog's architectures.
fn arch_name(arch: &str) -> String {
    match arch {
        "amd64" | "x86_64" | "x64" => "x64",
        "arm64" | "aarch64" => "aarch64",
        "i386" | "i586" | "i686" | "x86" | "x32" => "x86",
        "arm" | "arm32" | "aarch32" => "arm32",
        other => other,
    }
    .to_string()
}

/// The packages in a `packages` answer, newest Java version first, then in vendor order and
/// newest build first. Packages of vendors not offered, that cannot be downloaded directly, or
/// whose version cannot be read are left out; `lts_only` keeps long-term support releases.
pub fn parse_packages(text: &str, lts_only: bool) -> Result<Vec<Package>> {
    let mut packages: Vec<Package> = results(text)?
        .into_iter()
        .filter_map(|item| serde_json::from_value::<RawPackage>(item).ok())
        .filter(|raw| raw.directly_downloadable)
        .filter(|raw| !lts_only || raw.term_of_support.eq_ignore_ascii_case("lts"))
        .filter_map(|raw| {
            let vendor = vendor_by_catalog(&raw.distribution)?;
            let version = normalize_version(&raw.java_version)?;
            let mut features: BTreeSet<String> = raw
                .feature
                .iter()
                .filter_map(|f| {
                    f.as_str()
                        .or_else(|| f.get("name").and_then(Value::as_str))
                        .map(str::to_ascii_lowercase)
                })
                .collect();
            if raw.javafx_bundled {
                features.insert("javafx".into());
            }
            Some(Package {
                id: raw.id,
                vendor: vendor.id.into(),
                vendor_name: vendor.name.into(),
                version,
                major: raw.major_version,
                support: raw.term_of_support.to_ascii_lowercase(),
                early_access: raw.release_status.eq_ignore_ascii_case("ea"),
                os: raw.operating_system,
                arch: arch_name(&raw.architecture),
                package_type: raw.package_type,
                archive: raw.archive_type,
                filename: raw.filename,
                size: raw.size,
                free_for_production: raw.free_use_in_production,
                features: features.into_iter().collect(),
            })
        })
        .collect();
    let order = |vendor: &str| {
        VENDORS
            .iter()
            .position(|v| v.id == vendor)
            .unwrap_or(usize::MAX)
    };
    packages.sort_by(|a, b| {
        b.major
            .cmp(&a.major)
            .then_with(|| order(&a.vendor).cmp(&order(&b.vendor)))
            .then_with(|| compare_versions(&b.version, &a.version))
            .then_with(|| a.features.cmp(&b.features))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(packages)
}

/// Orders `21.0.10+8` after `21.0.9+11`: numbers by value, then the build.
fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let key = |v: &str| -> Vec<u64> {
        v.split(['.', '+', '-'])
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect()
    };
    key(a).cmp(&key(b))
}

/// The address listing the Java versions still maintained.
pub fn majors_url() -> String {
    format!(
        "{API}/major_versions?ea=true&ga=true&maintained=true&include_build=false&include_versions=false"
    )
}

/// The Java versions in a `major_versions` answer, newest first.
pub fn parse_majors(text: &str) -> Result<Vec<Major>> {
    let mut majors: Vec<Major> = results(text)?
        .into_iter()
        .filter_map(|item| {
            Some(Major {
                major: u32::try_from(item.get("major_version")?.as_u64()?).ok()?,
                support: item
                    .get("term_of_support")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_ascii_lowercase(),
                early_access: item.get("release_status").and_then(Value::as_str) == Some("ea"),
            })
        })
        .collect();
    majors.sort_by_key(|m| std::cmp::Reverse(m.major));
    majors.dedup_by_key(|m| m.major);
    Ok(majors)
}

/// The address describing package `id`.
pub fn resolve_url(id: &str) -> String {
    format!("{API}/ids/{}", encode(id))
}

/// Where package `id` is downloaded from, from an `ids` answer.
pub fn parse_resolved(id: &str, text: &str) -> Result<Resolved> {
    let item = results(text)?
        .into_iter()
        .next()
        .ok_or_else(|| Error::new("jdk.package-unknown").with("id", id))?;
    let text = |key: &str| {
        item.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let url = text("direct_download_uri").ok_or_else(|| invalid("no download address"))?;
    let checksum = text("checksum");
    Ok(Resolved {
        id: id.to_string(),
        filename: text("filename").unwrap_or_default(),
        url,
        checksum_type: checksum
            .as_ref()
            .and_then(|_| text("checksum_type"))
            .map(|t| t.to_ascii_lowercase()),
        checksum,
        checksum_url: text("checksum_uri"),
        signature_url: text("signature_uri"),
    })
}

/// Answers kept for a while, by address.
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
    VENDORS
        .iter()
        .map(|v| BTreeMap::from([("id", v.id), ("name", v.name)]))
        .collect()
}

#[cfg(test)]
#[path = "catalog_test.rs"]
mod tests;
