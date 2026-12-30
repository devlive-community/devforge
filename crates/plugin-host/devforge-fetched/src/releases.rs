//! The releases of an SDK its makers offer for download, for a provider of the toolchains plugin:
//! what it answers to `remoteOptions`, `listRemote` and `resolve`.

use std::cmp::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use devforge_process_sdk::Host;
use serde_json::{Value, json};

/// How long a list is reused.
const KEEP: Duration = Duration::from_secs(10 * 60);
/// How much of a list is read, in bytes: Go's says every file of every version.
const LIST_LIMIT: u64 = 16 << 20;

/// What a download is checked against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sum {
    Sha256(String),
    Sha512(String),
    /// The address of a text that holds its SHA-256 alone.
    At(String),
    /// The address of a list with a line `<SHA-256>  <file>` for it.
    In(String),
}

/// One version of an SDK, for this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sum: Sum,
    pub size: Option<u64>,
    /// Whether its makers support it for long.
    pub lts: bool,
}

impl Release {
    fn early(&self) -> bool {
        self.version.contains(|c: char| c.is_ascii_alphabetic())
    }

    fn file(&self) -> &str {
        self.url.rsplit('/').next().unwrap_or_default()
    }
}

/// The numbers of `version`, and what comes before a release after them.
fn parts(version: &str) -> (Vec<u64>, &str) {
    let end = version
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(version.len());
    let numbers = version[..end].split('.').filter_map(|n| n.parse().ok());
    (numbers.collect(), &version[end..])
}

/// How versions are ordered: a release comes after what came before it.
pub fn compare(a: &str, b: &str) -> Ordering {
    let ((a, early_a), (b, early_b)) = (parts(a), parts(b));
    let at = |numbers: &[u64], i: usize| numbers.get(i).copied().unwrap_or(0);
    (0..a.len().max(b.len()))
        .map(|i| at(&a, i).cmp(&at(&b, i)))
        .find(|order| order.is_ne())
        .unwrap_or(Ordering::Equal)
        .then_with(|| early_a.is_empty().cmp(&early_b.is_empty()))
        .then_with(|| early_a.cmp(early_b))
}

/// The first `count` numbers of `version`: its line, `1.24` of `1.24.3`.
fn line(version: &str, count: usize) -> String {
    let (numbers, _) = parts(version);
    let numbers: Vec<String> = numbers.iter().take(count).map(u64::to_string).collect();
    numbers.join(".")
}

type Kept = Arc<Mutex<Option<(Instant, Arc<Vec<Release>>)>>>;

/// The releases of an SDK, from one vendor.
#[derive(Debug, Clone)]
pub struct Releases {
    /// The vendor's id and name.
    vendor: (&'static str, &'static str),
    /// How many numbers tell one line of versions from the next: 1 where `24` is one, 2 where
    /// `1.24` is.
    line: usize,
    /// Reads them from the vendor, for this computer.
    read: fn(&Host) -> Result<Vec<Release>>,
    kept: Kept,
}

impl Releases {
    pub fn new(
        vendor: (&'static str, &'static str),
        line: usize,
        read: fn(&Host) -> Result<Vec<Release>>,
    ) -> Self {
        Self {
            vendor,
            line,
            read,
            kept: Kept::default(),
        }
    }

    /// Newest first, without what came before a release that is out.
    fn all(&self, host: &Host) -> Result<Arc<Vec<Release>>> {
        let kept = || self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, releases)) = kept().as_ref()
            && at.elapsed() < KEEP
        {
            return Ok(Arc::clone(releases));
        }
        let releases = Arc::new(ordered((self.read)(host)?));
        *kept() = Some((Instant::now(), Arc::clone(&releases)));
        Ok(releases)
    }

    /// The answer to `method` of the provider; none when it is not about downloads.
    pub fn answer(&self, host: &Host, method: &str, args: &Value) -> Option<Result<Value>> {
        let answer = match method {
            "remoteOptions" => self.all(host).map(|all| self.options(&all)),
            "listRemote" => self.all(host).map(|all| self.packages(&all, args)),
            "resolve" => self
                .all(host)
                .and_then(|all| resolve(&all, args, |url| text(host, url))),
            _ => return None,
        };
        Some(answer)
    }

    fn options(&self, all: &[Release]) -> Value {
        let mut lines: Vec<(String, bool, bool)> = Vec::new();
        for release in all {
            let name = line(&release.version, self.line);
            match lines.iter_mut().find(|(known, ..)| *known == name) {
                Some((_, early, lts)) => {
                    *early &= release.early();
                    *lts |= release.lts;
                }
                None => lines.push((name, release.early(), release.lts)),
            }
        }
        let versions = lines.into_iter().map(|(name, early, lts)| {
            json!({ "major": name, "earlyAccess": early, "support": lts.then_some("lts") })
        });
        json!({
            "vendors": [{ "id": self.vendor.0, "name": self.vendor.1 }],
            "versions": versions.collect::<Vec<_>>(),
        })
    }

    fn packages(&self, all: &[Release], query: &Value) -> Value {
        let vendors = query["vendors"].as_array().filter(|v| !v.is_empty());
        if vendors.is_some_and(|vendors| vendors.iter().all(|v| v != self.vendor.0)) {
            return json!({ "packages": [] });
        }
        let wanted = query["version"].as_str().unwrap_or_default();
        let (numbers, early) = parts(wanted);
        let packages = all.iter().filter(|release| {
            let (own, own_early) = parts(&release.version);
            own.starts_with(&numbers) && (early.is_empty() || early == own_early)
        });
        // What came before a release is not what one takes first.
        let (early, out): (Vec<&Release>, Vec<&Release>) = packages.partition(|r| r.early());
        let packages = out.into_iter().chain(early).map(|release| {
            json!({
                "id": release.version,
                "vendor": self.vendor.0,
                "vendorName": self.vendor.1,
                "version": release.version,
                "arch": if cfg!(target_arch = "aarch64") { "aarch64" } else { "x64" },
                "earlyAccess": release.early(),
                "support": release.lts.then_some("lts"),
                "size": release.size,
            })
        });
        json!({ "packages": packages.collect::<Vec<_>>() })
    }
}

/// `releases` newest first; what came before a release only when none came after it.
fn ordered(mut releases: Vec<Release>) -> Vec<Release> {
    releases.sort_by(|a, b| compare(&b.version, &a.version));
    let newest = releases.iter().find(|release| !release.early());
    if let Some(newest) = newest.map(|release| release.version.clone()) {
        releases.retain(|r| !r.early() || compare(&r.version, &newest).is_gt());
    }
    releases
}

/// Where the release `args` names is downloaded from, and its checksum.
fn resolve(all: &[Release], args: &Value, text: impl Fn(&str) -> Result<String>) -> Result<Value> {
    let id = args["id"].as_str().unwrap_or_default();
    let release = all.iter().find(|release| release.version == id);
    let release = release.ok_or_else(|| Error::new("toolchain.package-unknown").with("id", id))?;
    let mut answer = json!({
        "url": release.url,
        "filename": release.file(),
        "size": release.size,
    });
    match &release.sum {
        Sum::Sha256(sum) => answer["checksum"] = json!(sum),
        Sum::Sha512(sum) => {
            answer["checksum"] = json!(sum);
            answer["checksumType"] = json!("sha512");
        }
        Sum::At(url) => answer["checksumUrl"] = json!(url),
        Sum::In(url) => {
            let sum = sum_of(&text(url)?, release.file());
            answer["checksum"] =
                json!(sum.ok_or_else(|| Error::new("toolchain.checksum-missing"))?);
        }
    }
    Ok(answer)
}

/// The checksum of `file` in a list of `<checksum>  <file>`.
pub fn sum_of(list: &str, file: &str) -> Option<String> {
    list.lines().find_map(|line| {
        let (sum, name) = line.split_once(char::is_whitespace)?;
        (name.trim_start().trim_start_matches('*') == file).then(|| sum.to_string())
    })
}

/// The text at `url`; an error when the server answers with one.
pub fn text(host: &Host, url: &str) -> Result<String> {
    let read = host.fetch(url, Some(LIST_LIMIT))?;
    if read.status == 200 {
        return Ok(read.text);
    }
    Err(Error::new("download.http-status")
        .with("status", read.status.to_string())
        .with("url", url))
}

/// The JSON at `url`.
pub fn json(host: &Host, url: &str) -> Result<Value> {
    serde_json::from_str(&text(host, url)?).map_err(|error| {
        Error::new("toolchain.download-invalid").with("reason", format!("{url}: {error}"))
    })
}

#[cfg(test)]
#[path = "releases_test.rs"]
mod tests;
