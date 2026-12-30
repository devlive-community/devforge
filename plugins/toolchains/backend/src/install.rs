//! Installing a toolchain a provider offers for download, as one transaction: resolve where it
//! comes from, download and check it, unpack it next to where it will live, let the provider
//! say what it is (and where its home is inside), then move it into place in one rename.
//! Whatever fails, nothing half-made is left in the install folder.
//!
//! A provider whose `resolve` answers `{run: {program, args, env}}` has a package manager install it
//! instead (see [`installer`]); it is found on this machine afterwards.
//!
//! The provider's `resolve` answers `{url, filename, checksumType?, checksum?, checksumUrl?,
//! size?}`; a checksum is required, given or read from `checksumUrl`, SHA-256 unless `checksumType` is `sha512`. Its
//! `verify {dir}` answers `{toolchain}` for the unpacked folder `dir`, with a `home` inside it.
//!
//! Errors: `toolchain.download-invalid` (`reason`), `toolchain.checksum-missing`,
//! `toolchain.checksum-unsupported` (`algorithm`), `toolchain.verify-invalid` (`reason`),
//! `toolchain.install-exists` (`path`), those of [`devforge_fetched::archive`], and the steps' own.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::Value;

use crate::model::{Toolchain, ToolchainKind, ToolchainSource};
use devforge_fetched::archive::{self, Format, io_error};

/// The text keys of the install's steps, as its task shows them.
pub const STEP_RESOLVE: &str = "task.install.resolve";
pub const STEP_DOWNLOAD: &str = "task.install.download";
pub const STEP_UNPACK: &str = "task.install.unpack";
pub const STEP_VERIFY: &str = "task.install.verify";
pub const STEP_RUN: &str = "task.install.run";

/// What the install needs from the IDE and the provider.
pub trait Steps {
    /// The provider's `resolve` answer for the package.
    fn resolve(&self) -> Result<Value>;
    /// Reads a small text, such as a checksum file.
    fn fetch_text(&self, url: &str) -> Result<String>;
    /// Downloads `url` to `path` in the plugin's data folder, checked against `digest`;
    /// answers where it is.
    fn download(
        &self,
        url: &str,
        path: &str,
        digest: &Digest,
        size: Option<u64>,
    ) -> Result<PathBuf>;
    /// The provider's `verify` answer for the unpacked folder.
    fn verify(&self, dir: &Path) -> Result<Value>;
    /// The install reached the step `key`.
    fn step(&self, key: &str);
    /// Whether the user cancelled.
    fn cancelled(&self) -> bool;
}

/// What installs a package that is not a download: a package manager.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Installer {
    pub program: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
}

/// The installer in the provider's `resolve` answer, if that is what it says.
pub fn installer(resolved: &Value) -> Result<Option<Installer>> {
    let run = &resolved["run"];
    if run.is_null() {
        return Ok(None);
    }
    serde_json::from_value(run.clone())
        .map(Some)
        .map_err(|error| download_invalid(error.to_string()))
}

/// Where the provider downloads a package from.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolved {
    pub url: String,
    pub filename: String,
    #[serde(default)]
    pub checksum_type: Option<String>,
    #[serde(default)]
    pub checksum: Option<String>,
    #[serde(default)]
    pub checksum_url: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct Verified {
    toolchain: Value,
}

fn download_invalid(reason: impl Into<String>) -> Error {
    Error::new("toolchain.download-invalid").with("reason", reason.into())
}

fn verify_invalid(reason: impl Into<String>) -> Error {
    Error::new("toolchain.verify-invalid").with("reason", reason.into())
}

fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What a download is checked against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digest {
    /// `sha256` or `sha512`.
    pub algorithm: &'static str,
    /// Lowercase hex.
    pub value: String,
}

/// The checksum to check the download against (SHA-256 unless the provider says `sha512`):
/// the one given, or the first one in the text the checksum address holds (`<hex>  <file>` or
/// the bare value).
pub fn checksum(resolved: &Resolved, fetch: impl Fn(&str) -> Result<String>) -> Result<Digest> {
    let algorithm = resolved
        .checksum_type
        .as_deref()
        .unwrap_or("sha256")
        .to_ascii_lowercase()
        .replace('-', "");
    let (algorithm, length) = match algorithm.as_str() {
        "sha256" => ("sha256", 64),
        "sha512" => ("sha512", 128),
        _ => {
            return Err(Error::new("toolchain.checksum-unsupported").with("algorithm", algorithm));
        }
    };
    let value = match (&resolved.checksum, &resolved.checksum_url) {
        (Some(value), _) if !value.trim().is_empty() => value.trim().to_string(),
        (_, Some(url)) => fetch(url)?
            .split_whitespace()
            .find(|word| is_hex(word, length))
            .ok_or_else(|| Error::new("toolchain.checksum-missing"))?
            .to_string(),
        _ => return Err(Error::new("toolchain.checksum-missing")),
    };
    if is_hex(&value, length) {
        Ok(Digest {
            algorithm,
            value: value.to_ascii_lowercase(),
        })
    } else {
        Err(Error::new("toolchain.checksum-missing"))
    }
}

/// `filename` when it is a plain file name.
fn plain_name(filename: &str) -> Result<&str> {
    let plain = !filename.is_empty()
        && !filename.starts_with('.')
        && !filename.contains(['/', '\\'])
        && filename != "..";
    if plain {
        Ok(filename)
    } else {
        Err(download_invalid(format!("file name {filename}")))
    }
}

/// The folder an install goes to: `<vendor>-<version>-<arch>`, kept to safe characters.
pub fn folder_name(toolchain: &Toolchain) -> String {
    let name = match &toolchain.vendor {
        Some(vendor) => format!("{vendor}-{}-{}", toolchain.version, toolchain.arch.as_str()),
        None => format!("{}-{}", toolchain.version, toolchain.arch.as_str()),
    };
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The unpacked toolchain's top folder: the only folder in `staging`, else `staging` itself.
fn top_folder(staging: &Path) -> Result<PathBuf> {
    let entries: Vec<_> = std::fs::read_dir(staging)
        .map_err(|e| io_error(staging, &e))?
        .filter_map(std::result::Result::ok)
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with("._"))
        .collect();
    match entries.as_slice() {
        [only] if only.file_type().is_ok_and(|kind| kind.is_dir()) => Ok(only.path()),
        _ => Ok(staging.to_path_buf()),
    }
}

/// `path` relative to `top`, compared as given and as resolved by the system.
fn inside(path: &Path, top: &Path) -> Option<PathBuf> {
    if let Ok(rest) = path.strip_prefix(top) {
        return Some(rest.to_path_buf());
    }
    let path = std::fs::canonicalize(path).ok()?;
    let top = std::fs::canonicalize(top).ok()?;
    path.strip_prefix(top).ok().map(Path::to_path_buf)
}

/// Removes `path` (a folder or a file) when it is there; what cannot be removed stays.
fn remove(path: &Path) {
    if path.is_dir() {
        let _ = std::fs::remove_dir_all(path);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

fn cancelled(steps: &dyn Steps) -> Result<()> {
    if steps.cancelled() {
        Err(Error::new("task.cancelled"))
    } else {
        Ok(())
    }
}

/// Installs a toolchain of `kind` into a new folder of `root`; answers it, ready to record.
pub fn install(
    steps: &dyn Steps,
    kind: &ToolchainKind,
    root: &Path,
    size: Option<u64>,
) -> Result<Toolchain> {
    steps.step(STEP_RESOLVE);
    install_resolved(steps, steps.resolve()?, kind, root, size)
}

/// As [`install`], for the package the provider `resolved`.
pub fn install_resolved(
    steps: &dyn Steps,
    resolved: Value,
    kind: &ToolchainKind,
    root: &Path,
    size: Option<u64>,
) -> Result<Toolchain> {
    let resolved: Resolved =
        serde_json::from_value(resolved).map_err(|error| download_invalid(error.to_string()))?;
    let filename = plain_name(&resolved.filename)?;
    let format = Format::of(filename)?;
    let digest = checksum(&resolved, |url| steps.fetch_text(url))?;
    cancelled(steps)?;

    steps.step(STEP_DOWNLOAD);
    let archive = steps.download(
        &resolved.url,
        &format!("downloads/{filename}"),
        &digest,
        resolved.size.or(size),
    )?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let staging = root.join(format!(".unpacking-{}-{nanos}", std::process::id()));
    let outcome = place(steps, kind, root, &archive, format, &staging);
    remove(&staging);
    remove(&archive);
    let mut toolchain = outcome?;
    let sha512 = digest.algorithm == "sha512";
    toolchain.source = ToolchainSource::Downloaded {
        url: resolved.url,
        sha256: if sha512 {
            String::new()
        } else {
            digest.value.clone()
        },
        sha512: sha512.then_some(digest.value),
    };
    Ok(toolchain)
}

/// Unpacks `archive` into `staging`, verifies it and moves it to its folder in `root`.
fn place(
    steps: &dyn Steps,
    kind: &ToolchainKind,
    root: &Path,
    archive: &Path,
    format: Format,
    staging: &Path,
) -> Result<Toolchain> {
    cancelled(steps)?;
    steps.step(STEP_UNPACK);
    archive::unpack(archive, format, staging, &|| steps.cancelled())?;
    let top = top_folder(staging)?;
    cancelled(steps)?;

    steps.step(STEP_VERIFY);
    let Verified { toolchain } = serde_json::from_value(steps.verify(&top)?)
        .map_err(|error| verify_invalid(error.to_string()))?;
    let mut toolchain: Toolchain =
        serde_json::from_value(toolchain).map_err(|error| verify_invalid(error.to_string()))?;
    if &toolchain.kind != kind {
        return Err(verify_invalid(format!("kind {}", toolchain.kind)));
    }
    let home = inside(&toolchain.home, &top)
        .ok_or_else(|| verify_invalid(format!("home {}", toolchain.home.display())))?;
    let programs: Vec<(String, Option<PathBuf>)> = toolchain
        .executables
        .iter()
        .map(|(name, path)| (name.clone(), inside(path, &top)))
        .collect();
    cancelled(steps)?;

    let target = root.join(folder_name(&toolchain));
    if target.exists() {
        return Err(
            Error::new("toolchain.install-exists").with("path", target.display().to_string())
        );
    }
    std::fs::rename(&top, &target).map_err(|e| io_error(&target, &e))?;
    toolchain.home = target.join(home);
    for (name, rest) in programs {
        if let (Some(rest), Some(path)) = (rest, toolchain.executables.get_mut(&name)) {
            *path = target.join(rest);
        }
    }
    Ok(toolchain)
}

#[cfg(test)]
#[path = "install_test.rs"]
mod tests;
