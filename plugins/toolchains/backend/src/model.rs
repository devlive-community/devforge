//! What a toolchain is: a JDK, a Maven or Gradle distribution, a Node.js runtime… installed in
//! one folder, of one version and machine architecture, found or downloaded in some way.
//!
//! Errors: `toolchain.kind-invalid` (`kind`), `toolchain.version-invalid` (`version`),
//! `toolchain.requirement-invalid` (`requirement`), `toolchain.arch-unknown` (`arch`),
//! `toolchain.id-invalid` (`id`).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use devforge_base::{Error, Result};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The kind of tool: `jdk`, `maven`, `gradle`, `node`… Lowercase letters, digits and `-`, so
/// providers can add kinds without this plugin knowing them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ToolchainKind(String);

impl ToolchainKind {
    pub fn new(kind: &str) -> Result<Self> {
        let valid = !kind.is_empty()
            && kind.len() <= 32
            && kind.starts_with(|c: char| c.is_ascii_lowercase())
            && kind
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if valid {
            Ok(Self(kind.to_string()))
        } else {
            Err(Error::new("toolchain.kind-invalid").with("kind", kind))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ToolchainKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for ToolchainKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ToolchainKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::new(&text).map_err(serde::de::Error::custom)
    }
}

/// A machine architecture, by the names toolchain vendors use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Arch {
    X64,
    Aarch64,
    X86,
    Arm32,
    Riscv64,
    Ppc64le,
    S390x,
    /// Runs anywhere, such as a Maven distribution.
    Any,
}

impl Arch {
    /// The architecture this process runs on.
    pub fn host() -> Self {
        match std::env::consts::ARCH {
            "aarch64" => Self::Aarch64,
            "x86" => Self::X86,
            "arm" => Self::Arm32,
            "riscv64" => Self::Riscv64,
            "powerpc64" => Self::Ppc64le,
            "s390x" => Self::S390x,
            _ => Self::X64,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::Aarch64 => "aarch64",
            Self::X86 => "x86",
            Self::Arm32 => "arm32",
            Self::Riscv64 => "riscv64",
            Self::Ppc64le => "ppc64le",
            Self::S390x => "s390x",
            Self::Any => "any",
        }
    }

    /// Whether a toolchain built for `self` runs on `host`.
    pub fn runs_on(self, host: Self) -> bool {
        self == Self::Any || self == host
    }
}

impl FromStr for Arch {
    type Err = Error;

    /// Also takes the other common spellings (`amd64`, `x86_64`, `arm64`, `i686`…).
    fn from_str(text: &str) -> Result<Self> {
        Ok(match text.to_ascii_lowercase().as_str() {
            "x64" | "x86_64" | "amd64" => Self::X64,
            "aarch64" | "arm64" => Self::Aarch64,
            "x86" | "x32" | "i386" | "i586" | "i686" => Self::X86,
            "arm32" | "arm" | "armv7" | "aarch32" => Self::Arm32,
            "riscv64" => Self::Riscv64,
            "ppc64le" => Self::Ppc64le,
            "s390x" => Self::S390x,
            "any" | "noarch" => Self::Any,
            _ => return Err(Error::new("toolchain.arch-unknown").with("arch", text)),
        })
    }
}

/// A version as toolchains write it: numbers separated by dots, then optionally `-<pre-release>`
/// and `+<build>`, as in `21.0.5+11`, `3.9.9`, `8.10-rc-1` or `22-ea+5`.
///
/// Missing numbers count as zero (`21` equals `21.0.0`). A pre-release sorts before its release;
/// builds sort after the version without one, by number when both are numbers. The text it was
/// read from is kept for display.
#[derive(Debug, Clone)]
pub struct Version {
    text: String,
    numbers: Vec<u64>,
    pre: Option<String>,
    build: Option<String>,
}

impl Version {
    pub fn parse(text: &str) -> Result<Self> {
        let invalid = || Error::new("toolchain.version-invalid").with("version", text);
        let trimmed = text.trim();
        let (rest, build) = match trimmed.split_once('+') {
            Some((rest, build)) => (rest, Some(build)),
            None => (trimmed, None),
        };
        let (core, pre) = match rest.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (rest, None),
        };
        let numbers = core
            .split('.')
            .map(|part| {
                (!part.is_empty() && part.len() <= 18 && part.bytes().all(|b| b.is_ascii_digit()))
                    .then(|| part.parse::<u64>().ok())
                    .flatten()
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(invalid)?;
        let label = |part: Option<&str>| -> Result<Option<String>> {
            match part {
                None => Ok(None),
                Some(label)
                    if !label.is_empty()
                        && label
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) =>
                {
                    Ok(Some(label.to_string()))
                }
                Some(_) => Err(invalid()),
            }
        };
        Ok(Self {
            text: trimmed.to_string(),
            numbers,
            pre: label(pre)?,
            build: label(build)?,
        })
    }

    /// The numbers before any pre-release or build.
    pub fn numbers(&self) -> &[u64] {
        &self.numbers
    }

    /// The first number: the feature release of a JDK, the major version of others.
    pub fn major(&self) -> u64 {
        self.numbers[0]
    }

    pub fn is_pre_release(&self) -> bool {
        self.pre.is_some()
    }

    fn number(&self, index: usize) -> u64 {
        self.numbers.get(index).copied().unwrap_or(0)
    }
}

/// Labels compare part by part: numbers by value and before words, words by text.
fn compare_labels(a: &str, b: &str) -> Ordering {
    let mut left = a.split(['.', '-', '_']);
    let mut right = b.split(['.', '-', '_']);
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let length = self.numbers.len().max(other.numbers.len());
        (0..length)
            .map(|index| self.number(index).cmp(&other.number(index)))
            .find(|order| *order != Ordering::Equal)
            .unwrap_or(Ordering::Equal)
            .then_with(|| match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => compare_labels(a, b),
            })
            .then_with(|| match (&self.build, &other.build) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Less,
                (Some(_), None) => Ordering::Greater,
                (Some(a), Some(b)) => compare_labels(a, b),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Version {}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl FromStr for Version {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        Self::parse(text)
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text)
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// One condition of a [`VersionReq`].
#[derive(Debug, Clone, PartialEq, Eq)]
enum Condition {
    /// The version starts with these numbers: `21` takes 21.0.5, `3.9` takes 3.9.9.
    Prefix(Vec<u64>),
    AtLeast(Version),
    Above(Version),
    AtMost(Version),
    Below(Version),
    Exactly(Version),
}

/// Which versions a project accepts, as a comma-separated list of conditions that all hold:
/// `21` (any 21.x), `21+` (21 or later), `>=17`, `<22`, `>17, <=21`, `=21.0.5+11`, or `*`.
///
/// Pre-releases are accepted only when a condition names a pre-release itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionReq {
    text: String,
    conditions: Vec<Condition>,
    pre_release: bool,
}

impl VersionReq {
    /// Any version that is not a pre-release.
    pub fn any() -> Self {
        Self {
            text: "*".into(),
            conditions: Vec::new(),
            pre_release: false,
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        let invalid = || Error::new("toolchain.requirement-invalid").with("requirement", text);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(invalid());
        }
        if trimmed == "*" {
            return Ok(Self::any());
        }
        let mut conditions = Vec::new();
        let mut pre_release = false;
        for part in trimmed.split(',').map(str::trim) {
            let version = |rest: &str| Version::parse(rest.trim()).map_err(|_| invalid());
            let condition = if let Some(rest) = part.strip_prefix(">=") {
                Condition::AtLeast(version(rest)?)
            } else if let Some(rest) = part.strip_prefix("<=") {
                Condition::AtMost(version(rest)?)
            } else if let Some(rest) = part.strip_prefix('>') {
                Condition::Above(version(rest)?)
            } else if let Some(rest) = part.strip_prefix('<') {
                Condition::Below(version(rest)?)
            } else if let Some(rest) = part.strip_prefix('=') {
                Condition::Exactly(version(rest)?)
            } else if let Some(rest) = part.strip_suffix('+') {
                Condition::AtLeast(version(rest)?)
            } else {
                let version = version(part)?;
                if version.pre.is_some() || version.build.is_some() {
                    Condition::Exactly(version)
                } else {
                    Condition::Prefix(version.numbers)
                }
            };
            pre_release |= match &condition {
                Condition::Prefix(_) => false,
                Condition::AtLeast(v)
                | Condition::Above(v)
                | Condition::AtMost(v)
                | Condition::Below(v)
                | Condition::Exactly(v) => v.is_pre_release(),
            };
            conditions.push(condition);
        }
        Ok(Self {
            text: trimmed.to_string(),
            conditions,
            pre_release,
        })
    }

    pub fn matches(&self, version: &Version) -> bool {
        if version.is_pre_release() && !self.pre_release {
            return false;
        }
        self.conditions.iter().all(|condition| match condition {
            Condition::Prefix(numbers) => numbers
                .iter()
                .enumerate()
                .all(|(index, number)| version.number(index) == *number),
            Condition::AtLeast(bound) => version >= bound,
            Condition::Above(bound) => version > bound,
            Condition::AtMost(bound) => version <= bound,
            Condition::Below(bound) => version < bound,
            Condition::Exactly(bound) => version == bound,
        })
    }
}

impl fmt::Display for VersionReq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl Serialize for VersionReq {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text)
    }
}

impl<'de> Deserialize<'de> for VersionReq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// Stable id of a toolchain: `<kind>:<vendor or ->:<version>:<arch>`, such as
/// `jdk:temurin:21.0.5+11:aarch64` or `maven:-:3.9.9:any`.
///
/// Another folder with the same of all these has a fifth part, made from the folder.
///
/// Empty until made from the toolchain's fields ([`Toolchain::new`], or the registry on adding).
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ToolchainId(String);

impl ToolchainId {
    pub fn of(kind: &ToolchainKind, vendor: Option<&str>, version: &Version, arch: Arch) -> Self {
        Self(format!(
            "{kind}:{}:{version}:{}",
            vendor.unwrap_or("-"),
            arch.as_str()
        ))
    }

    /// The id of a toolchain like the one with this id, in the folder `home`.
    pub fn at(&self, home: &str) -> Self {
        // FNV-1a, which stays the same in every version of this plugin.
        let hash = home.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        Self(format!("{}:{hash:016x}", self.0))
    }

    pub fn parse(text: &str) -> Result<Self> {
        let parts: Vec<&str> = text.split(':').collect();
        let place = parts.get(4);
        let valid = matches!(parts.len(), 4 | 5)
            && place.is_none_or(|p| p.len() == 16 && p.bytes().all(|b| b.is_ascii_hexdigit()))
            && ToolchainKind::new(parts[0]).is_ok()
            && !parts[1].is_empty()
            && Version::parse(parts[2]).is_ok()
            && parts[3].parse::<Arch>().is_ok();
        if valid {
            Ok(Self(text.to_string()))
        } else {
            Err(Error::new("toolchain.id-invalid").with("id", text))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ToolchainId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// How a toolchain came to be known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ToolchainSource {
    /// Found on the machine; `how` says where, such as `JAVA_HOME` or `sdkman`.
    Detected { how: String },
    /// Downloaded and checked against `sha256`, or `sha512` when that is what its source
    /// publishes (then `sha256` is empty).
    #[serde(rename_all = "camelCase")]
    Downloaded {
        url: String,
        #[serde(default)]
        sha256: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sha512: Option<String>,
    },
    /// A folder the user pointed at.
    Manual,
}

/// One toolchain installed on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Toolchain {
    /// Made from the other fields; providers may leave it out.
    #[serde(default)]
    pub id: ToolchainId,
    pub kind: ToolchainKind,
    /// `temurin`, `zulu`, `corretto`… for kinds with vendors.
    #[serde(default)]
    pub vendor: Option<String>,
    pub version: Version,
    pub arch: Arch,
    /// Its folder; the program itself when it is in one with many others, such as `/usr/bin`.
    pub home: PathBuf,
    pub source: ToolchainSource,
    /// What this build has beyond the plain toolchain, such as `javafx` or `crac` for a JDK.
    #[serde(default)]
    pub features: BTreeSet<String>,
    /// The programs it brings by name, such as `java` and `javac`.
    #[serde(default)]
    pub executables: BTreeMap<String, PathBuf>,
}

impl Toolchain {
    /// A toolchain with its id made from its other fields.
    pub fn new(
        kind: ToolchainKind,
        vendor: Option<String>,
        version: Version,
        arch: Arch,
        home: PathBuf,
        source: ToolchainSource,
    ) -> Self {
        Self {
            id: ToolchainId::of(&kind, vendor.as_deref(), &version, arch),
            kind,
            vendor,
            version,
            arch,
            home,
            source,
            features: BTreeSet::new(),
            executables: BTreeMap::new(),
        }
    }
}

/// What a project needs of a toolchain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolchainRequirement {
    pub kind: ToolchainKind,
    #[serde(default = "VersionReq::any")]
    pub version: VersionReq,
    #[serde(default)]
    pub vendor: Option<String>,
    #[serde(default)]
    pub features: BTreeSet<String>,
}

impl ToolchainRequirement {
    /// Whether `toolchain` meets the requirement on a machine of architecture `host`.
    pub fn accepts(&self, toolchain: &Toolchain, host: Arch) -> bool {
        toolchain.kind == self.kind
            && self.version.matches(&toolchain.version)
            && self.vendor.as_ref().is_none_or(|vendor| {
                toolchain
                    .vendor
                    .as_ref()
                    .is_some_and(|own| own.eq_ignore_ascii_case(vendor))
            })
            && self.features.is_subset(&toolchain.features)
            && toolchain.arch.runs_on(host)
    }
}

#[cfg(test)]
#[path = "model_test.rs"]
mod tests;
