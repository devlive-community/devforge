//! Staging: a package is unpacked and checked next to the live plugins, never in place.
//!
//! [`Staging::stage`] unpacks into a temporary directory while hashing every file, verifies
//! the digest list, validates the manifest and the files it references, checks that the plugin
//! runs on this platform, and only then renames the directory to `<id>@<version>`. Anything
//! that fails leaves no staged directory behind.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use devforge_base::{Error, Result};
use devforge_plugin_manifest::{Manifest, Permissions, Severity, validate, validate_files};
use devforge_plugin_resolver::Environment;
use sha2::{Digest, Sha256};

use crate::package::{
    AUTHOR_SIGNATURE, DIGESTS_FILE, MANIFEST_FILE, MARKETPLACE_SIGNATURE, PackageLimits, entries,
    hex, is_unlisted, parse_digests,
};

/// Where a plugin is going to run.
#[derive(Debug, Clone)]
pub struct Target {
    pub environment: Environment,
    /// `macos`, `windows` or `linux`.
    pub os: String,
    /// `x86_64` or `aarch64`.
    pub arch: String,
}

impl Target {
    /// This machine, with the given platform and API versions.
    pub fn current(environment: Environment) -> Self {
        Self {
            environment,
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
        }
    }
}

/// A verified package, unpacked and ready to be installed.
#[derive(Debug, Clone, PartialEq)]
pub struct StagedPlugin {
    pub manifest: Manifest,
    pub dir: PathBuf,
    /// sha256 of the digest list: identifies the package contents.
    pub digest: String,
    /// The digest list exactly as packaged; signatures sign these bytes.
    pub digests: Vec<u8>,
    pub author_signature: Option<Vec<u8>>,
    pub marketplace_signature: Option<Vec<u8>>,
}

fn io_error(code: &'static str, path: &Path, error: &std::io::Error) -> Error {
    Error::new(code)
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// The staging directory, e.g. `data_dir/devforge/plugins/staging`.
#[derive(Debug)]
pub struct Staging {
    root: PathBuf,
    limits: PackageLimits,
    counter: AtomicU64,
}

const TEMP_PREFIX: &str = ".tmp-";

impl Staging {
    pub fn new(root: PathBuf) -> Self {
        Self::with_limits(root, PackageLimits::default())
    }

    pub fn with_limits(root: PathBuf, limits: PackageLimits) -> Self {
        Self {
            root,
            limits,
            counter: AtomicU64::new(0),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Unpacks and verifies `package` for `target`.
    pub fn stage(&self, package: &Path, target: &Target) -> Result<StagedPlugin> {
        fs::create_dir_all(&self.root)
            .map_err(|e| io_error("plugin.staging.io", &self.root, &e))?;
        let file =
            File::open(package).map_err(|e| io_error("plugin.package.unreadable", package, &e))?;
        let mut zip = zip::ZipArchive::new(BufReader::new(file)).map_err(|e| {
            Error::new("plugin.package.unreadable")
                .with("path", package.display().to_string())
                .with("reason", e.to_string())
        })?;
        let temp = self.root.join(format!(
            "{TEMP_PREFIX}{}-{}",
            std::process::id(),
            self.counter.fetch_add(1, Ordering::Relaxed)
        ));
        let staged = self.unpack(&mut zip, &temp, target);
        match staged {
            Ok(staged) => Ok(staged),
            Err(error) => {
                let _ = fs::remove_dir_all(&temp);
                Err(error)
            }
        }
    }

    fn unpack<R: Read + std::io::Seek>(
        &self,
        zip: &mut zip::ZipArchive<R>,
        temp: &Path,
        target: &Target,
    ) -> Result<StagedPlugin> {
        let files = entries(zip, &self.limits)?;
        fs::create_dir_all(temp).map_err(|e| io_error("plugin.staging.io", temp, &e))?;
        let mut actual = BTreeMap::new();
        let mut total = 0_u64;
        for (index, entry) in &files {
            let mut file = zip.by_index(*index).map_err(|e| {
                Error::new("plugin.package.unreadable").with("reason", e.to_string())
            })?;
            let destination = temp.join(&entry.path);
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| io_error("plugin.staging.io", parent, &e))?;
            }
            let mut out = File::create(&destination)
                .map_err(|e| io_error("plugin.staging.io", &destination, &e))?;
            let mut hasher = Sha256::new();
            let mut written = 0_u64;
            let mut buffer = vec![0; 64 * 1024];
            loop {
                let read = file.read(&mut buffer).map_err(|e| {
                    Error::new("plugin.package.unreadable")
                        .with("path", &*entry.path)
                        .with("reason", e.to_string())
                })?;
                if read == 0 {
                    break;
                }
                written += read as u64;
                total += read as u64;
                if written > self.limits.max_file_bytes || total > self.limits.max_total_bytes {
                    return Err(Error::new("plugin.package.too-large").with("path", &*entry.path));
                }
                hasher.update(&buffer[..read]);
                out.write_all(&buffer[..read])
                    .map_err(|e| io_error("plugin.staging.io", &destination, &e))?;
            }
            drop(out);
            set_executable(&destination, entry.executable)?;
            actual.insert(entry.path.clone(), hex(&hasher.finalize()));
        }

        let read = |path: &str| fs::read(temp.join(path)).ok();
        let digests =
            read(DIGESTS_FILE).ok_or_else(|| Error::new("plugin.package.digests-missing"))?;
        let text = std::str::from_utf8(&digests)
            .map_err(|_| Error::new("plugin.package.digests-malformed").with("line", 0))?;
        verify(&parse_digests(text)?, &actual)?;

        let manifest_text = fs::read_to_string(temp.join(MANIFEST_FILE))
            .map_err(|_| Error::new("plugin.package.manifest-missing"))?;
        let manifest = Manifest::parse(&manifest_text)?;
        let exists = |path: &str| actual.contains_key(path);
        if let Some(problem) = validate(&manifest)
            .into_iter()
            .chain(validate_files(&manifest, &exists))
            .find(|d| d.severity == Severity::Error)
        {
            return Err(Error::new("plugin.manifest.invalid")
                .with("plugin", manifest.id().as_str())
                .caused_by(problem.problem));
        }
        check_target(&manifest, target)?;

        let dir = self
            .root
            .join(format!("{}@{}", manifest.id(), manifest.plugin.version));
        if dir.exists() {
            fs::remove_dir_all(&dir).map_err(|e| io_error("plugin.staging.io", &dir, &e))?;
        }
        fs::rename(temp, &dir).map_err(|e| io_error("plugin.staging.io", &dir, &e))?;
        Ok(StagedPlugin {
            digest: hex(&Sha256::digest(&digests)),
            digests,
            author_signature: fs::read(dir.join(AUTHOR_SIGNATURE)).ok(),
            marketplace_signature: fs::read(dir.join(MARKETPLACE_SIGNATURE)).ok(),
            manifest,
            dir,
        })
    }

    /// Removes a staged plugin that will not be installed.
    pub fn discard(&self, staged: &StagedPlugin) -> Result<()> {
        if !staged.dir.starts_with(&self.root) {
            return Err(
                Error::new("plugin.staging.outside").with("path", staged.dir.display().to_string())
            );
        }
        match fs::remove_dir_all(&staged.dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io_error("plugin.staging.io", &staged.dir, &e)),
        }
    }

    /// Deletes half-unpacked directories left by an interrupted run.
    pub fn clean_temporaries(&self) -> Result<usize> {
        let Ok(listing) = fs::read_dir(&self.root) else {
            return Ok(0);
        };
        let mut removed = 0;
        for entry in listing.flatten() {
            if entry.file_name().to_string_lossy().starts_with(TEMP_PREFIX) {
                fs::remove_dir_all(entry.path())
                    .map_err(|e| io_error("plugin.staging.io", &entry.path(), &e))?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// Every listed file must be present with its digest, and every unpacked file listed.
fn verify(listed: &BTreeMap<String, String>, actual: &BTreeMap<String, String>) -> Result<()> {
    for (path, digest) in listed {
        match actual.get(path) {
            None => return Err(Error::new("plugin.package.file-missing").with("path", &**path)),
            Some(found) if found != digest => {
                return Err(Error::new("plugin.package.digest-mismatch").with("path", &**path));
            }
            Some(_) => {}
        }
    }
    if let Some(extra) = actual
        .keys()
        .find(|path| !is_unlisted(path) && !listed.contains_key(*path))
    {
        return Err(Error::new("plugin.package.file-unlisted").with("path", &**extra));
    }
    Ok(())
}

fn incompatible(manifest: &Manifest, what: &str, required: String, current: String) -> Error {
    Error::new("plugin.package.incompatible")
        .with("plugin", manifest.id().as_str())
        .with("requirement", what)
        .with("required", required)
        .with("current", current)
}

/// Platform and API versions, operating system and architecture.
pub fn check_target(manifest: &Manifest, target: &Target) -> Result<()> {
    let compatibility = &manifest.compatibility;
    if let Some(range) = &compatibility.platform
        && !range.matches(&target.environment.platform)
    {
        return Err(incompatible(
            manifest,
            "platform",
            range.to_string(),
            target.environment.platform.to_string(),
        ));
    }
    for (api, range) in &compatibility.api {
        match target.environment.api.get(api) {
            Some(version) if range.matches(version) => {}
            found => {
                return Err(incompatible(
                    manifest,
                    api,
                    range.to_string(),
                    found.map_or_else(|| "-".to_string(), ToString::to_string),
                ));
            }
        }
    }
    if !compatibility.os.is_empty() && !compatibility.os.contains(&target.os) {
        return Err(incompatible(
            manifest,
            "os",
            compatibility.os.join(", "),
            target.os.clone(),
        ));
    }
    if !compatibility.arch.is_empty() && !compatibility.arch.contains(&target.arch) {
        return Err(incompatible(
            manifest,
            "arch",
            compatibility.arch.join(", "),
            target.arch.clone(),
        ));
    }
    Ok(())
}

/// Permissions in `new` that `old` did not have; an update with any must be confirmed again.
pub fn added_permissions(old: &Permissions, new: &Permissions) -> Permissions {
    let added = |old: &[String], new: &[String]| -> Vec<String> {
        new.iter()
            .filter(|entry| !old.contains(entry))
            .cloned()
            .collect()
    };
    Permissions {
        fs: added(&old.fs, &new.fs),
        process: added(&old.process, &new.process),
        network: added(&old.network, &new.network),
        workspace: added(&old.workspace, &new.workspace),
        ui: added(&old.ui, &new.ui),
        secrets: added(&old.secrets, &new.secrets),
    }
}

#[cfg(unix)]
fn set_executable(path: &Path, executable: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if executable { 0o755 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|e| io_error("plugin.staging.io", path, &e))
}

#[cfg(not(unix))]
fn set_executable(_path: &Path, _executable: bool) -> Result<()> {
    Ok(())
}

#[cfg(test)]
#[path = "staging_test.rs"]
mod tests;
