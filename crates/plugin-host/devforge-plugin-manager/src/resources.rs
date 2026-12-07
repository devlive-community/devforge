//! On-demand plugin resources: large external components a plugin declares in its manifest
//! and downloads when first needed.
//!
//! A resource is stored once under `data_dir/devforge/resources/<id>@<version>@<sha256 prefix>`
//! and shared by every plugin that declares the same one. Downloads go to a temporary
//! directory, are checked against the declared size and sha256, unpacked when they are
//! archives and moved into place with a rename, so a resource directory is always complete.
//! Which plugins use which resource is kept in `references.txt`; resources nobody uses any
//! more are removed by [`ResourceStore::collect_garbage`].
//!
//! The transfer itself belongs to a [`Fetcher`], so the IDE's downloader (proxy, mirrors,
//! resuming) and tests can plug in.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_plugin_manifest::{ResourceDecl, ResourceKind, archive_format};
use sha2::{Digest, Sha256};

use crate::package::{check_path, hex};

/// Moves bytes from a URL into a writer.
pub trait Fetcher: Send + Sync {
    /// Writes the body found at `url` to `out`, stopping with `Error::cancelled()` once
    /// `cancel` is set.
    fn fetch(&self, url: &str, out: &mut dyn Write, cancel: &CancellationToken) -> Result<()>;
}

const REFERENCES: &str = "references.txt";
const SETTINGS_PREFIX: &str = "@settings:";

fn io_error(path: &Path, error: &io::Error) -> Error {
    Error::new("plugin.resource.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// The directory name of a resource: the same id, version and contents share one directory.
pub fn resource_key(decl: &ResourceDecl) -> String {
    let prefix = decl.sha256.get(..16).unwrap_or(&decl.sha256);
    format!("{}@{}@{prefix}", decl.id, decl.version)
}

/// The file name a single-file resource is stored under: the last segment of its URL.
fn file_name(decl: &ResourceDecl) -> String {
    let path = decl.url.split(['?', '#']).next().unwrap_or(&decl.url);
    match path.rsplit('/').next() {
        Some(name) if check_path(name).is_ok() => name.to_string(),
        _ => decl.id.clone(),
    }
}

/// Writes through to a file while counting and hashing, refusing more than `limit` bytes.
struct Checked<W> {
    inner: W,
    hasher: Sha256,
    written: u64,
    limit: u64,
}

impl<W: Write> Write for Checked<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.written + buf.len() as u64 > self.limit {
            self.written += buf.len() as u64;
            return Err(io::Error::other("larger than declared"));
        }
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        self.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// The shared resource directory.
#[derive(Debug)]
pub struct ResourceStore {
    root: PathBuf,
    counter: AtomicU64,
    /// Resource key → plugins using it.
    references: Mutex<BTreeMap<String, BTreeSet<PluginId>>>,
    /// One download at a time, so two plugins asking for the same resource share it.
    downloading: Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

impl ResourceStore {
    /// `data_dir/devforge/resources`.
    pub fn under(data_dir: &Path) -> Result<Self> {
        Self::open(data_dir.join("devforge").join("resources"))
    }

    /// Opens (or starts) the store at `root`. Unreadable reference lines are skipped.
    pub fn open(root: PathBuf) -> Result<Self> {
        let path = root.join(REFERENCES);
        let mut references: BTreeMap<String, BTreeSet<PluginId>> = BTreeMap::new();
        match fs::read_to_string(&path) {
            Ok(text) => {
                for line in text.lines().filter(|line| !line.trim().is_empty()) {
                    let parsed = line
                        .split_once(' ')
                        .and_then(|(key, plugin)| Some((key, PluginId::parse(plugin).ok()?)));
                    match parsed {
                        Some((key, plugin)) => {
                            references
                                .entry(key.to_string())
                                .or_default()
                                .insert(plugin);
                        }
                        None => tracing::warn!(line, "skipping a malformed resource reference"),
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(&path, &error)),
        }
        Ok(Self {
            root,
            counter: AtomicU64::new(0),
            references: Mutex::new(references),
            downloading: Mutex::new(()),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the resource lives once present: the unpacked directory of an archive, the file
    /// itself otherwise.
    pub fn path(&self, decl: &ResourceDecl) -> PathBuf {
        let dir = self.root.join(resource_key(decl));
        match decl.kind {
            ResourceKind::Archive => dir,
            ResourceKind::File | ResourceKind::Jar => dir.join(file_name(decl)),
        }
    }

    pub fn is_present(&self, decl: &ResourceDecl) -> bool {
        self.root.join(resource_key(decl)).is_dir()
    }

    /// The plugins using each resource.
    pub fn references(&self) -> BTreeMap<String, BTreeSet<PluginId>> {
        lock(&self.references).clone()
    }

    fn save(&self, references: &BTreeMap<String, BTreeSet<PluginId>>) -> Result<()> {
        fs::create_dir_all(&self.root).map_err(|e| io_error(&self.root, &e))?;
        let mut text = String::new();
        for (key, plugins) in references {
            for plugin in plugins {
                text.push_str(&format!("{key} {plugin}\n"));
            }
        }
        let path = self.root.join(REFERENCES);
        let temp = self.root.join(format!("{REFERENCES}.tmp"));
        fs::write(&temp, text).map_err(|e| io_error(&temp, &e))?;
        fs::rename(&temp, &path).map_err(|e| io_error(&path, &e))
    }

    fn reference(&self, plugin: &PluginId, key: &str) -> Result<()> {
        let mut references = lock(&self.references);
        if references
            .entry(key.to_string())
            .or_default()
            .insert(plugin.clone())
        {
            self.save(&references)?;
        }
        Ok(())
    }

    /// Makes the resource present for `plugin` and returns its [`path`](Self::path).
    /// `url` is tried first, then the mirrors; a `@settings:<key>` mirror stands for the URLs
    /// `settings` returns for that key. Only `https` URLs are used.
    pub fn ensure(
        &self,
        plugin: &PluginId,
        decl: &ResourceDecl,
        settings: &dyn Fn(&str) -> Vec<String>,
        fetcher: &dyn Fetcher,
        cancel: &CancellationToken,
    ) -> Result<PathBuf> {
        let key = resource_key(decl);
        {
            let _busy = lock(&self.downloading);
            if !self.is_present(decl) {
                self.download(decl, &key, settings, fetcher, cancel)?;
            }
        }
        self.reference(plugin, &key)?;
        Ok(self.path(decl))
    }

    fn candidates(decl: &ResourceDecl, settings: &dyn Fn(&str) -> Vec<String>) -> Vec<String> {
        let mut urls = vec![decl.url.clone()];
        for mirror in &decl.mirrors {
            match mirror.strip_prefix(SETTINGS_PREFIX) {
                Some(key) => urls.extend(settings(key)),
                None => urls.push(mirror.clone()),
            }
        }
        let mut seen = BTreeSet::new();
        urls.retain(|url| url.starts_with("https://") && seen.insert(url.clone()));
        urls
    }

    fn download(
        &self,
        decl: &ResourceDecl,
        key: &str,
        settings: &dyn Fn(&str) -> Vec<String>,
        fetcher: &dyn Fetcher,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let temp = self.root.join(format!(
            ".tmp-{}-{}",
            std::process::id(),
            self.counter.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&temp).map_err(|e| io_error(&temp, &e))?;
        let result = self.download_into(decl, key, &temp, settings, fetcher, cancel);
        let _ = fs::remove_dir_all(&temp);
        result
    }

    fn download_into(
        &self,
        decl: &ResourceDecl,
        key: &str,
        temp: &Path,
        settings: &dyn Fn(&str) -> Vec<String>,
        fetcher: &dyn Fetcher,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let file = temp.join("download");
        let urls = Self::candidates(decl, settings);
        let mut last = None;
        let mut fetched = false;
        for url in &urls {
            cancel.check()?;
            match fetch_checked(decl, url, &file, fetcher, cancel) {
                Ok(()) => {
                    fetched = true;
                    break;
                }
                Err(error) if error.is_cancelled() => return Err(error),
                Err(error) => {
                    tracing::warn!(resource = %key, url, code = error.code(), "resource download failed");
                    last = Some(error);
                }
            }
        }
        if !fetched {
            let error = Error::new("plugin.resource.unavailable")
                .with("resource", decl.id.as_str())
                .with("attempts", urls.len());
            return Err(match last {
                Some(cause) => error.caused_by(cause),
                None => error,
            });
        }
        let content = temp.join("content");
        fs::create_dir_all(&content).map_err(|e| io_error(&content, &e))?;
        match decl.kind {
            ResourceKind::Archive => match archive_format(&decl.url) {
                Some("zip") => unpack_zip(&file, &content)?,
                Some(_) => unpack_tar_gz(&file, &content)?,
                None => {
                    return Err(Error::new("plugin.resource.unknown-archive")
                        .with("resource", decl.id.as_str()));
                }
            },
            ResourceKind::File | ResourceKind::Jar => {
                let target = content.join(file_name(decl));
                fs::rename(&file, &target).map_err(|e| io_error(&target, &e))?;
            }
        }
        let dir = self.root.join(key);
        fs::rename(&content, &dir).map_err(|e| io_error(&dir, &e))
    }

    /// `plugin` no longer uses the resource.
    pub fn release(&self, plugin: &PluginId, decl: &ResourceDecl) -> Result<()> {
        let mut references = lock(&self.references);
        let key = resource_key(decl);
        let changed = references
            .get_mut(&key)
            .is_some_and(|plugins| plugins.remove(plugin));
        if changed {
            references.retain(|_, plugins| !plugins.is_empty());
            self.save(&references)?;
        }
        Ok(())
    }

    /// `plugin` no longer uses any resource, e.g. after it was uninstalled.
    pub fn release_plugin(&self, plugin: &PluginId) -> Result<()> {
        let mut references = lock(&self.references);
        let before = references.values().map(BTreeSet::len).sum::<usize>();
        for plugins in references.values_mut() {
            plugins.remove(plugin);
        }
        references.retain(|_, plugins| !plugins.is_empty());
        if references.values().map(BTreeSet::len).sum::<usize>() != before {
            self.save(&references)?;
        }
        Ok(())
    }

    /// Removes resources no plugin uses and leftover temporary directories. Returns the keys of
    /// the removed resources.
    pub fn collect_garbage(&self) -> Result<Vec<String>> {
        let _busy = lock(&self.downloading);
        let references = lock(&self.references);
        let listing = match fs::read_dir(&self.root) {
            Ok(listing) => listing,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(io_error(&self.root, &error)),
        };
        let mut removed = Vec::new();
        for entry in listing.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if name.starts_with(".tmp-") {
                let _ = fs::remove_dir_all(&path);
            } else if !references.contains_key(&name) {
                fs::remove_dir_all(&path).map_err(|e| io_error(&path, &e))?;
                removed.push(name);
            }
        }
        removed.sort();
        Ok(removed)
    }
}

/// Fetches `url` into `file` and checks size and sha256.
fn fetch_checked(
    decl: &ResourceDecl,
    url: &str,
    file: &Path,
    fetcher: &dyn Fetcher,
    cancel: &CancellationToken,
) -> Result<()> {
    let out = File::create(file).map_err(|e| io_error(file, &e))?;
    let mut checked = Checked {
        inner: io::BufWriter::new(out),
        hasher: Sha256::new(),
        written: 0,
        limit: decl.size,
    };
    let fetched = fetcher.fetch(url, &mut checked, cancel);
    let size_error = |actual: u64| {
        Error::new("plugin.resource.size-mismatch")
            .with("resource", decl.id.as_str())
            .with("url", url)
            .with("expected", decl.size)
            .with("actual", actual)
    };
    if checked.written > decl.size {
        return Err(size_error(checked.written));
    }
    fetched?;
    checked.flush().map_err(|e| io_error(file, &e))?;
    if checked.written != decl.size {
        return Err(size_error(checked.written));
    }
    if hex(&checked.hasher.finalize()) != decl.sha256 {
        return Err(Error::new("plugin.resource.digest-mismatch")
            .with("resource", decl.id.as_str())
            .with("url", url));
    }
    Ok(())
}

/// Writes one archive entry below `dir` after checking its path.
fn write_entry(dir: &Path, name: &str, reader: &mut dyn Read, executable: bool) -> Result<()> {
    check_path(name)?;
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
    }
    let mut out = File::create(&path).map_err(|e| io_error(&path, &e))?;
    io::copy(reader, &mut out).map_err(|e| io_error(&path, &e))?;
    set_executable(&path, executable)
}

fn archive_error(file: &Path, reason: impl ToString) -> Error {
    Error::new("plugin.resource.bad-archive")
        .with("path", file.display().to_string())
        .with("reason", reason.to_string())
}

fn unpack_zip(file: &Path, dir: &Path) -> Result<()> {
    let reader = BufReader::new(File::open(file).map_err(|e| io_error(file, &e))?);
    let mut zip = zip::ZipArchive::new(reader).map_err(|e| archive_error(file, e))?;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|e| archive_error(file, e))?;
        let name = entry
            .name()
            .map_err(|e| archive_error(file, e))?
            .into_owned();
        if entry.is_dir() {
            check_path(name.trim_end_matches('/'))?;
            continue;
        }
        if entry.is_symlink() {
            return Err(Error::new("plugin.resource.unsupported-entry").with("path", name));
        }
        let executable = entry.unix_mode().is_some_and(|mode| mode & 0o111 != 0);
        write_entry(dir, &name, &mut entry, executable)?;
    }
    Ok(())
}

fn unpack_tar_gz(file: &Path, dir: &Path) -> Result<()> {
    let reader = BufReader::new(File::open(file).map_err(|e| io_error(file, &e))?);
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(reader));
    let entries = archive.entries().map_err(|e| archive_error(file, e))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| archive_error(file, e))?;
        let raw = entry.path().map_err(|e| archive_error(file, e))?;
        let name = raw.to_string_lossy().replace('\\', "/");
        let name = name
            .trim_start_matches("./")
            .trim_end_matches('/')
            .to_string();
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            if !name.is_empty() && name != "." {
                check_path(&name)?;
            }
            continue;
        }
        if kind.is_pax_global_extensions() || kind.is_pax_local_extensions() {
            continue;
        }
        if !kind.is_file() {
            return Err(Error::new("plugin.resource.unsupported-entry").with("path", name));
        }
        let executable = entry.header().mode().is_ok_and(|mode| mode & 0o111 != 0);
        write_entry(dir, &name, &mut entry, executable)?;
    }
    Ok(())
}

#[cfg(unix)]
fn set_executable(path: &Path, executable: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = if executable { 0o755 } else { 0o644 };
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|e| io_error(path, &e))
}

#[cfg(not(unix))]
fn set_executable(_path: &Path, _executable: bool) -> Result<()> {
    Ok(())
}

#[cfg(test)]
#[path = "resources_test.rs"]
mod tests;
