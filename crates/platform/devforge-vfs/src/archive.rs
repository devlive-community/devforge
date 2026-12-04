//! Read-only providers for zip-based archives (`jar://`, `zip://`).
//!
//! The archive part of a path is either a local file (`jar:///libs/a.jar!/A.class`) or an
//! entry of another archive (`jar:///a.zip!/lib/b.jar!/C.class`); nested archives are read
//! into memory. Opened archives are cached and reopened when the file on disk changes.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::sync::{Arc, Mutex};

use devforge_base::{Error, Result};
use zip::ZipArchive;

use crate::local::io_error;
use crate::path::{Scheme, VfsPath};
use crate::provider::{DirEntry, FileKind, FileSystemProvider, Metadata};

/// How many opened archives stay cached.
const CACHE_CAPACITY: usize = 64;

trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

#[derive(Debug, Clone, Copy)]
struct EntryInfo {
    kind: FileKind,
    len: u64,
    /// Index in the zip central directory; `None` for synthesized directories.
    index: Option<usize>,
}

/// Identity of the archive bytes, used to detect changes on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified_ms: Option<i64>,
}

struct OpenArchive {
    stamp: Stamp,
    /// Entry paths without leading or trailing `/`; the root directory is `""`.
    entries: BTreeMap<String, EntryInfo>,
    reader: Mutex<ZipArchive<Box<dyn ReadSeek>>>,
}

/// A zip-format archive provider serving one scheme.
pub struct ArchiveFileSystem {
    scheme: String,
    cache: Mutex<Vec<(String, Arc<OpenArchive>)>>,
}

impl fmt::Debug for ArchiveFileSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArchiveFileSystem")
            .field("scheme", &self.scheme)
            .finish_non_exhaustive()
    }
}

impl ArchiveFileSystem {
    /// Provider for `jar://` paths (jar, war, ear and any zip-format archive).
    pub fn jar() -> Self {
        Self::with_scheme(Scheme::JAR)
    }

    /// Provider for `zip://` paths.
    pub fn zip() -> Self {
        Self::with_scheme("zip")
    }

    fn with_scheme(scheme: &str) -> Self {
        Self {
            scheme: scheme.to_string(),
            cache: Mutex::new(Vec::new()),
        }
    }

    /// Splits `path` into the opened archive and the entry key inside it.
    fn locate(&self, path: &VfsPath) -> Result<(Arc<OpenArchive>, String)> {
        let (archive, entry) = path
            .archive_split()
            .ok_or_else(|| Error::new("vfs.archive.not-an-entry").with("path", path.to_string()))?;
        let opened = self.open(path.scheme(), archive)?;
        Ok((opened, entry.trim_matches('/').to_string()))
    }

    fn open(&self, scheme: &Scheme, archive: &str) -> Result<Arc<OpenArchive>> {
        let (stamp, source) = self.source(scheme, archive)?;
        let mut cache = self
            .cache
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(position) = cache.iter().position(|(key, _)| key == archive) {
            let (key, opened) = cache.remove(position);
            if opened.stamp == stamp {
                cache.insert(0, (key, Arc::clone(&opened)));
                return Ok(opened);
            }
        }
        let opened = Arc::new(read_archive(archive, stamp, source()?)?);
        cache.insert(0, (archive.to_string(), Arc::clone(&opened)));
        cache.truncate(CACHE_CAPACITY);
        Ok(opened)
    }

    /// The stamp of the archive bytes and a deferred opener for them.
    #[allow(clippy::type_complexity)]
    fn source(
        &self,
        scheme: &Scheme,
        archive: &str,
    ) -> Result<(Stamp, Box<dyn FnOnce() -> Result<Box<dyn ReadSeek>> + '_>)> {
        if archive.contains("!/") {
            // Nested archive: the outer entry's bytes are the archive.
            let outer = VfsPath::new(scheme.clone(), archive)?;
            let bytes = self.read(&outer)?;
            let stamp = Stamp {
                len: bytes.len() as u64,
                modified_ms: Some(content_hash(&bytes)),
            };
            let reader: Box<dyn ReadSeek> = Box::new(Cursor::new(bytes));
            return Ok((stamp, Box::new(move || Ok(reader))));
        }
        let local_path = VfsPath::new(Scheme::parse(Scheme::FILE)?, archive)?;
        let local = local_path
            .to_local()
            .ok_or_else(|| Error::new("vfs.path.invalid").with("path", archive))?;
        let meta = std::fs::metadata(&local).map_err(|err| io_error(&err, &local))?;
        let stamp = Stamp {
            len: meta.len(),
            modified_ms: meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|duration| i64::try_from(duration.as_millis()).ok()),
        };
        Ok((
            stamp,
            Box::new(move || {
                let file = File::open(&local).map_err(|err| io_error(&err, &local))?;
                Ok(Box::new(file) as Box<dyn ReadSeek>)
            }),
        ))
    }
}

fn read_archive(archive: &str, stamp: Stamp, reader: Box<dyn ReadSeek>) -> Result<OpenArchive> {
    let corrupt = |reason: String| {
        Error::new("vfs.archive.corrupt")
            .with("archive", archive)
            .with("reason", reason)
    };
    let mut zip = ZipArchive::new(reader).map_err(|err| corrupt(err.to_string()))?;
    let mut entries = BTreeMap::new();
    entries.insert(String::new(), directory());
    for index in 0..zip.len() {
        let file = zip
            .by_index_raw(index)
            .map_err(|err| corrupt(err.to_string()))?;
        let name = file
            .name()
            .map_err(|err| corrupt(err.to_string()))?
            .replace('\\', "/");
        let key = name.trim_matches('/').to_string();
        if key.is_empty() || key.split('/').any(|segment| segment == "..") {
            continue;
        }
        // Synthesize parent directories that the archive does not list explicitly.
        let mut parent = key.as_str();
        while let Some((dir, _)) = parent.rsplit_once('/') {
            entries.entry(dir.to_string()).or_insert_with(directory);
            parent = dir;
        }
        let info = if file.is_dir() {
            directory()
        } else {
            EntryInfo {
                kind: FileKind::File,
                len: file.size(),
                index: Some(index),
            }
        };
        entries.insert(key, info);
    }
    Ok(OpenArchive {
        stamp,
        entries,
        reader: Mutex::new(zip),
    })
}

fn directory() -> EntryInfo {
    EntryInfo {
        kind: FileKind::Directory,
        len: 0,
        index: None,
    }
}

/// A cheap fingerprint for in-memory nested archives (FNV-1a).
fn content_hash(bytes: &[u8]) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    i64::from_ne_bytes(hash.to_ne_bytes())
}

fn not_found(path: &VfsPath) -> Error {
    Error::new("vfs.io.not-found").with("path", path.to_string())
}

impl FileSystemProvider for ArchiveFileSystem {
    fn scheme(&self) -> &str {
        &self.scheme
    }

    fn metadata(&self, path: &VfsPath) -> Result<Metadata> {
        let (archive, key) = self.locate(path)?;
        let info = archive.entries.get(&key).ok_or_else(|| not_found(path))?;
        Ok(Metadata {
            kind: info.kind,
            len: info.len,
            modified_ms: None,
            readonly: true,
            symlink: false,
        })
    }

    fn read(&self, path: &VfsPath) -> Result<Vec<u8>> {
        let (archive, key) = self.locate(path)?;
        let info = archive.entries.get(&key).ok_or_else(|| not_found(path))?;
        let index = info
            .index
            .ok_or_else(|| Error::new("vfs.io.is-a-directory").with("path", path.to_string()))?;
        let mut zip = archive
            .reader
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let failed = |reason: String| {
            Error::new("vfs.archive.read-failed")
                .with("path", path.to_string())
                .with("reason", reason)
        };
        let mut file = zip.by_index(index).map_err(|err| failed(err.to_string()))?;
        let mut bytes = Vec::with_capacity(usize::try_from(info.len).unwrap_or(0));
        file.read_to_end(&mut bytes)
            .map_err(|err| failed(err.to_string()))?;
        Ok(bytes)
    }

    fn read_dir(&self, path: &VfsPath) -> Result<Vec<DirEntry>> {
        let (archive, key) = self.locate(path)?;
        match archive.entries.get(&key) {
            Some(info) if info.kind == FileKind::Directory => {}
            Some(_) => {
                return Err(Error::new("vfs.io.not-a-directory").with("path", path.to_string()));
            }
            None => return Err(not_found(path)),
        }
        let prefix = if key.is_empty() {
            String::new()
        } else {
            format!("{key}/")
        };
        let mut children = Vec::new();
        for (name, info) in archive.entries.range(prefix.clone()..) {
            let Some(rest) = name.strip_prefix(&prefix) else {
                break;
            };
            if rest.is_empty() || rest.contains('/') {
                continue;
            }
            children.push(DirEntry {
                path: path.join(rest)?,
                kind: info.kind,
            });
        }
        children.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(children)
    }
}

#[cfg(test)]
#[path = "archive_test.rs"]
mod tests;
