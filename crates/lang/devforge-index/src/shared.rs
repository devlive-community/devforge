//! Shared indexes: the indexes of a library that does not change (a JDK, an artifact), built
//! once, kept in one file and read by every project that uses the library, instead of being
//! built in each.
//!
//! A bundle (`*.dfsi`), integers `varint` unsigned LEB128 unless said otherwise:
//!
//! - the magic `DFSHARED` and the format version (`u32` little-endian);
//! - the bundle's key (`varint` length and UTF-8), which names the library and its content,
//!   and the platform version that wrote it (likewise);
//! - the library's files: their count, then each path (length and UTF-8). A file is its
//!   place in this list;
//! - the indexes: their count, then for each its id (length and UTF-8), its version, the
//!   count of its keys and, in key order, each key (length and bytes) with the count of its
//!   files and each file (`varint`) with its value (length and bytes);
//! - the SHA-256 of every byte before it.
//!
//! Opening reads the whole bundle and checks its digest and every length, so a cut, changed
//! or foreign file is refused. An index whose version is not the one its indexer has now
//! offers nothing (see [`SharedIndex::index`]).

use std::collections::{BTreeMap, HashMap};
use std::ops::ControlFlow;
use std::path::Path;

use devforge_base::{Error, Result};
use sha2::{Digest, Sha256};

use crate::file_index::Entries;
use crate::varint::{self, Reader, corrupt};

const MAGIC: &[u8; 8] = b"DFSHARED";
/// The version of the bundle format.
pub const SHARED_FORMAT: u32 = 1;
const DIGEST: usize = 32;
/// Bundles above this size are refused.
const MAX_BUNDLE: u64 = 2 << 30;

/// One index of a bundle: each key's files, each with its value.
pub type SharedEntries = BTreeMap<Vec<u8>, Vec<(u32, Vec<u8>)>>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Index {
    version: u32,
    entries: SharedEntries,
}

/// Gathers the files of a library and what each index found in them, then writes a bundle.
#[derive(Debug, Clone)]
pub struct SharedBuilder {
    key: String,
    files: Vec<String>,
    indexes: BTreeMap<String, Index>,
}

impl SharedBuilder {
    /// A bundle named `key` of the indexes `indexes` (id and version).
    pub fn new(key: &str, indexes: &[(String, u32)]) -> Self {
        Self {
            key: key.to_string(),
            files: Vec::new(),
            indexes: indexes
                .iter()
                .map(|(id, version)| {
                    let index = Index {
                        version: *version,
                        entries: BTreeMap::new(),
                    };
                    (id.clone(), index)
                })
                .collect(),
        }
    }

    /// Adds the file at `path` (a path in the library, such as `jrt:/java.base/A.class`) and
    /// what each index found in it; entries of an index the bundle does not hold are dropped.
    pub fn add(&mut self, path: &str, found: &HashMap<String, Entries>) {
        let file = self.files.len() as u32;
        self.files.push(path.to_string());
        for (id, entries) in found {
            let Some(index) = self.indexes.get_mut(id) else {
                continue;
            };
            for (key, value) in entries {
                index
                    .entries
                    .entry(key.clone())
                    .or_default()
                    .push((file, value.clone()));
            }
        }
    }

    pub fn files(&self) -> usize {
        self.files.len()
    }

    /// The bundle's bytes, written by platform version `platform`.
    pub fn encode(&self, platform: &str) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&SHARED_FORMAT.to_le_bytes());
        varint::put_bytes(&mut out, self.key.as_bytes());
        varint::put_bytes(&mut out, platform.as_bytes());
        varint::put(&mut out, self.files.len() as u64);
        for path in &self.files {
            varint::put_bytes(&mut out, path.as_bytes());
        }
        varint::put(&mut out, self.indexes.len() as u64);
        for (id, index) in &self.indexes {
            varint::put_bytes(&mut out, id.as_bytes());
            varint::put(&mut out, u64::from(index.version));
            varint::put(&mut out, index.entries.len() as u64);
            for (key, files) in &index.entries {
                varint::put_bytes(&mut out, key);
                varint::put(&mut out, files.len() as u64);
                for (file, value) in files {
                    varint::put(&mut out, u64::from(*file));
                    varint::put_bytes(&mut out, value);
                }
            }
        }
        let digest: [u8; DIGEST] = Sha256::digest(&out).into();
        out.extend_from_slice(&digest);
        out
    }

    /// Writes the bundle to `path`, whole or not at all: it is written beside it first.
    pub fn write(&self, path: &Path, platform: &str) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
        }
        let partial = path.with_extension("partial");
        std::fs::write(&partial, self.encode(platform)).map_err(|e| io_error(&partial, &e))?;
        std::fs::rename(&partial, path).map_err(|e| io_error(path, &e))
    }
}

/// A bundle, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedIndex {
    key: String,
    platform: String,
    files: Vec<String>,
    indexes: HashMap<String, Index>,
}

impl SharedIndex {
    /// Reads the bundle at `path`; `index.shared.corrupt` when it is not a whole bundle.
    pub fn open(path: &Path) -> Result<Self> {
        let len = std::fs::metadata(path)
            .map_err(|e| io_error(path, &e))?
            .len();
        if len > MAX_BUNDLE {
            return Err(refused("too-large"));
        }
        let bytes = std::fs::read(path).map_err(|e| io_error(path, &e))?;
        Self::decode(&bytes)
    }

    /// Reads a bundle from its bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < MAGIC.len() + 4 + DIGEST || !bytes.starts_with(MAGIC) {
            return Err(refused("magic"));
        }
        let (body, digest) = bytes.split_at(bytes.len() - DIGEST);
        if Sha256::digest(body).as_slice() != digest {
            return Err(refused("digest"));
        }
        Self::read(&body[MAGIC.len()..]).map_err(|e| refused(e.code()))
    }

    fn read(body: &[u8]) -> Result<Self> {
        let mut reader = Reader::new(body);
        if reader.u32_le()? != SHARED_FORMAT {
            return Err(corrupt("format"));
        }
        let key = text(reader.bytes()?)?;
        let platform = text(reader.bytes()?)?;
        let count = reader.len()?;
        let mut files = Vec::with_capacity(count.min(reader.remaining()));
        for _ in 0..count {
            files.push(text(reader.bytes()?)?);
        }
        let mut indexes = HashMap::new();
        for _ in 0..reader.len()? {
            let id = text(reader.bytes()?)?;
            let version = reader.u32_varint()?;
            let mut entries = BTreeMap::new();
            for _ in 0..reader.len()? {
                let key = reader.bytes()?.to_vec();
                let count = reader.len()?;
                let mut holders = Vec::with_capacity(count.min(reader.remaining()));
                for _ in 0..count {
                    let file = reader.u32_varint()?;
                    if file as usize >= files.len() {
                        return Err(corrupt("file"));
                    }
                    holders.push((file, reader.bytes()?.to_vec()));
                }
                entries.insert(key, holders);
            }
            indexes.insert(id, Index { version, entries });
        }
        if reader.remaining() != 0 {
            return Err(corrupt("trailing"));
        }
        Ok(Self {
            key,
            platform,
            files,
            indexes,
        })
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    /// The platform version that wrote it.
    pub fn platform(&self) -> &str {
        &self.platform
    }

    /// The path of file `file`.
    pub fn path(&self, file: u32) -> Option<&str> {
        self.files.get(file as usize).map(String::as_str)
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    /// The ids and versions of its indexes.
    pub fn index_versions(&self) -> BTreeMap<&str, u32> {
        self.indexes
            .iter()
            .map(|(id, index)| (id.as_str(), index.version))
            .collect()
    }

    /// Index `id` when the bundle holds it at `version`.
    pub fn index(&self, id: &str, version: u32) -> Option<&SharedEntries> {
        self.indexes
            .get(id)
            .filter(|index| index.version == version)
            .map(|index| &index.entries)
    }

    /// The files of `key` in index `id` at `version`, with their values.
    pub fn get(&self, id: &str, version: u32, key: &[u8]) -> &[(u32, Vec<u8>)] {
        self.index(id, version)
            .and_then(|entries| entries.get(key))
            .map_or(&[], Vec::as_slice)
    }

    /// Visits the keys starting with `prefix` in index `id` at `version`, in order, until
    /// `visit` breaks.
    pub fn scan_prefix(
        &self,
        id: &str,
        version: u32,
        prefix: &[u8],
        mut visit: impl FnMut(&[u8], &[(u32, Vec<u8>)]) -> ControlFlow<()>,
    ) {
        let Some(entries) = self.index(id, version) else {
            return;
        };
        for (key, files) in entries.range(prefix.to_vec()..) {
            if !key.starts_with(prefix) || visit(key, files).is_break() {
                return;
            }
        }
    }
}

/// Whether `key` may name a bundle: letters, digits, `.`, `_` and `-`, not starting with `.`.
pub fn valid_shared_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && !key.starts_with('.')
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn text(bytes: &[u8]) -> Result<String> {
    String::from_utf8(bytes.to_vec()).map_err(|_| corrupt("utf8"))
}

fn refused(reason: &str) -> Error {
    Error::new("index.shared.corrupt").with("reason", reason)
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("index.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

#[cfg(test)]
#[path = "shared_test.rs"]
mod tests;
