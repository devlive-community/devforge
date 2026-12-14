//! The plugin package (`.dfp`): a zip archive with `plugin.toml` at the top and a digest list
//! of every file in `META-INF/MANIFEST.sha256`.
//!
//! The digest list has one line per file, `<sha256 hex>  <path>\n`, sorted by path, covering
//! every file except itself and the signatures (`META-INF/author.sig`,
//! `META-INF/marketplace.sig`), which sign the list. Paths are relative, `/`-separated, without
//! empty, `.` or `..` segments; two paths may not differ only in letter case, so a package
//! unpacks the same on every file system. Symbolic links are refused.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::{Read, Seek, Write};

use devforge_base::{Error, Result};
use devforge_plugin_manifest::{Manifest, Severity, validate, validate_files};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, System, ZipWriter};

pub const MANIFEST_FILE: &str = "plugin.toml";
pub const DIGESTS_FILE: &str = "META-INF/MANIFEST.sha256";
pub const AUTHOR_SIGNATURE: &str = "META-INF/author.sig";
pub const MARKETPLACE_SIGNATURE: &str = "META-INF/marketplace.sig";

/// Files of a package not covered by the digest list.
pub(crate) fn is_unlisted(path: &str) -> bool {
    matches!(
        path,
        DIGESTS_FILE | AUTHOR_SIGNATURE | MARKETPLACE_SIGNATURE
    )
}

/// Bounds a package must stay within; checked against the bytes actually unpacked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackageLimits {
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
}

impl Default for PackageLimits {
    fn default() -> Self {
        Self {
            max_files: 20_000,
            max_file_bytes: 512 << 20,
            max_total_bytes: 2 << 30,
        }
    }
}

pub(crate) fn invalid_path(path: &str) -> Error {
    Error::new("plugin.package.path-invalid").with("path", path)
}

/// Checks a package path (see the module docs).
pub fn check_path(path: &str) -> Result<()> {
    let valid = !path.is_empty()
        && !path.contains(['\\', ':', '\0'])
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."));
    if valid {
        Ok(())
    } else {
        Err(invalid_path(path))
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// The digest list text for `digests` (path → sha256 hex).
pub fn render_digests(digests: &BTreeMap<String, String>) -> String {
    digests
        .iter()
        .map(|(path, digest)| format!("{digest}  {path}\n"))
        .collect()
}

/// Parses a digest list, insisting on the exact form [`render_digests`] writes.
pub fn parse_digests(text: &str) -> Result<BTreeMap<String, String>> {
    let malformed = |line: usize| Error::new("plugin.package.digests-malformed").with("line", line);
    if !text.is_empty() && !text.ends_with('\n') {
        return Err(malformed(text.lines().count()));
    }
    let mut digests = BTreeMap::new();
    let mut previous: Option<&str> = None;
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let (digest, path) = line.split_once("  ").ok_or_else(|| malformed(number))?;
        let digest_ok = digest.len() == 64
            && digest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !digest_ok || check_path(path).is_err() || previous.is_some_and(|p| p >= path) {
            return Err(malformed(number));
        }
        previous = Some(path);
        digests.insert(path.to_string(), digest.to_string());
    }
    Ok(digests)
}

/// Writes packages; the digest list is computed on [`PackageBuilder::write`].
#[derive(Debug, Default, Clone)]
pub struct PackageBuilder {
    files: BTreeMap<String, (Vec<u8>, bool)>,
}

impl PackageBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a file; a later file with the same path replaces it.
    pub fn file(&mut self, path: &str, bytes: impl Into<Vec<u8>>) -> Result<&mut Self> {
        self.add(path, bytes.into(), false)
    }

    /// Adds a file that unpacks as executable (process plugin binaries).
    pub fn executable(&mut self, path: &str, bytes: impl Into<Vec<u8>>) -> Result<&mut Self> {
        self.add(path, bytes.into(), true)
    }

    fn add(&mut self, path: &str, bytes: Vec<u8>, executable: bool) -> Result<&mut Self> {
        check_path(path)?;
        if path == DIGESTS_FILE {
            return Err(invalid_path(path));
        }
        self.files.insert(path.to_string(), (bytes, executable));
        Ok(self)
    }

    /// The digest list of the files added so far.
    pub fn digests(&self) -> String {
        let digests = self
            .files
            .iter()
            .filter(|(path, _)| !is_unlisted(path))
            .map(|(path, (bytes, _))| (path.clone(), hex(&Sha256::digest(bytes))))
            .collect();
        render_digests(&digests)
    }

    pub fn write<W: Write + Seek>(&self, writer: W) -> Result<W> {
        let failed = |e: &dyn std::fmt::Display| {
            Error::new("plugin.package.write-failed").with("reason", e.to_string())
        };
        let mut zip = ZipWriter::new(writer);
        // Made on Unix whatever the machine: a zip made on Windows is marked DOS otherwise,
        // and its readers drop the modes, so binaries would no longer run where they unpack.
        let options = |executable: bool| {
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .system(System::Unix)
                .unix_permissions(if executable { 0o755 } else { 0o644 })
        };
        let digests = self.digests();
        let all = self
            .files
            .iter()
            .map(|(path, (bytes, executable))| (path.as_str(), bytes.as_slice(), *executable))
            .chain(std::iter::once((DIGESTS_FILE, digests.as_bytes(), false)));
        for (path, bytes, executable) in all {
            zip.start_file(path, options(executable))
                .map_err(|e| failed(&e))?;
            zip.write_all(bytes).map_err(|e| failed(&e))?;
        }
        zip.finish().map_err(|e| failed(&e))
    }
}

/// One file read out of a package, before it is written anywhere.
pub(crate) struct Entry {
    pub path: String,
    pub executable: bool,
}

/// Lists the files of an archive after checking names, kinds and counts. Directories are
/// skipped.
pub(crate) fn entries<R: Read + Seek>(
    zip: &mut zip::ZipArchive<R>,
    limits: &PackageLimits,
) -> Result<Vec<(usize, Entry)>> {
    let unreadable = |e: &dyn std::fmt::Display| {
        Error::new("plugin.package.unreadable").with("reason", e.to_string())
    };
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for index in 0..zip.len() {
        let file = zip.by_index_raw(index).map_err(|e| unreadable(&e))?;
        let name = file.name().map_err(|e| unreadable(&e))?.into_owned();
        if file.is_dir() {
            continue;
        }
        check_path(&name)?;
        if file.is_symlink() {
            return Err(Error::new("plugin.package.symlink").with("path", name));
        }
        if !seen.insert(name.to_lowercase()) {
            return Err(Error::new("plugin.package.path-duplicate").with("path", name));
        }
        if out.len() == limits.max_files {
            return Err(Error::new("plugin.package.too-many-files").with("limit", limits.max_files));
        }
        let executable = file.unix_mode().is_some_and(|mode| mode & 0o111 != 0);
        out.push((
            index,
            Entry {
                path: name,
                executable,
            },
        ));
    }
    Ok(out)
}

/// Every listed file must be present with its digest, and every unpacked file listed.
pub(crate) fn verify_listing(
    listed: &BTreeMap<String, String>,
    actual: &BTreeMap<String, String>,
) -> Result<()> {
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

/// Parses a packaged manifest and checks it, including that the files it names are present.
pub(crate) fn checked_manifest(text: &str, exists: &dyn Fn(&str) -> bool) -> Result<Manifest> {
    let manifest = Manifest::parse(text)?;
    if let Some(problem) = validate(&manifest)
        .into_iter()
        .chain(validate_files(&manifest, exists))
        .find(|d| d.severity == Severity::Error)
    {
        return Err(Error::new("plugin.manifest.invalid")
            .with("plugin", manifest.id().as_str())
            .caused_by(problem.problem));
    }
    Ok(manifest)
}

impl PackageBuilder {
    /// Reads a package back, checking names, sizes and the digest list, so a damaged or
    /// altered package cannot be signed again. The digest list is dropped: [`Self::digests`]
    /// renders the same bytes. Signatures are kept as files.
    pub fn read<R: Read + Seek>(reader: R, limits: &PackageLimits) -> Result<Self> {
        let unreadable = |e: &dyn std::fmt::Display| {
            Error::new("plugin.package.unreadable").with("reason", e.to_string())
        };
        let mut zip = zip::ZipArchive::new(reader).map_err(|e| unreadable(&e))?;
        let mut builder = Self::new();
        let mut listed = None;
        let mut actual = BTreeMap::new();
        let mut total = 0_u64;
        for (index, entry) in entries(&mut zip, limits)? {
            let file = zip.by_index(index).map_err(|e| unreadable(&e))?;
            let mut bytes = Vec::new();
            file.take(limits.max_file_bytes + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| unreadable(&e))?;
            total += bytes.len() as u64;
            if bytes.len() as u64 > limits.max_file_bytes || total > limits.max_total_bytes {
                return Err(Error::new("plugin.package.too-large").with("path", &*entry.path));
            }
            if entry.path == DIGESTS_FILE {
                listed = Some(bytes);
                continue;
            }
            actual.insert(entry.path.clone(), hex(&Sha256::digest(&bytes)));
            builder.files.insert(entry.path, (bytes, entry.executable));
        }
        let listed = listed.ok_or_else(|| Error::new("plugin.package.digests-missing"))?;
        let text = std::str::from_utf8(&listed)
            .map_err(|_| Error::new("plugin.package.digests-malformed").with("line", 0))?;
        verify_listing(&parse_digests(text)?, &actual)?;
        Ok(builder)
    }

    /// The bytes of a file added or read.
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.files.get(path).map(|(bytes, _)| bytes.as_slice())
    }

    /// Paths of every file, in order.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// Removes a file; used to replace a signature.
    pub fn remove(&mut self, path: &str) -> &mut Self {
        self.files.remove(path);
        self
    }

    /// The manifest, checked as staging checks it (without the platform compatibility).
    pub fn manifest(&self) -> Result<Manifest> {
        let text = self
            .get(MANIFEST_FILE)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .ok_or_else(|| Error::new("plugin.package.manifest-missing"))?;
        checked_manifest(text, &|path| self.files.contains_key(path))
    }
}

#[cfg(test)]
#[path = "package_test.rs"]
mod tests;
