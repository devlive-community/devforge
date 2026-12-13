//! What an index found in a content, by the content's hash: a file whose content the index has
//! read before (in another file, on another branch) is not read again.
//!
//! Kept in the index's directory as `content.cache`: the magic `DFIDXCCH` and its version
//! (`u32`), then records, oldest first, each the SHA-256 of a content, a `varint` length, the
//! entries (a `varint` count, then each key and value as a `varint` length and bytes), and the
//! CRC-32 of the record before it. A record cut short at the end (the program stopped while
//! writing it) is dropped. New records stay in memory until the index is flushed. Past
//! [`Options::max_cache_bytes`](crate::Options) the file keeps its newest records, up to half
//! of that.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use sha2::{Digest, Sha256};

use crate::file_index::Entries;
use crate::segment::write_file;
use crate::varint::{self, Reader, corrupt};

pub const CACHE: &str = "content.cache";
const MAGIC: &[u8; 8] = b"DFIDXCCH";
const VERSION: u32 = 1;
const PREAMBLE: u64 = 12;

/// The SHA-256 of a content.
pub type ContentHash = [u8; 32];

/// The hash of `content`.
pub fn hash(content: &[u8]) -> ContentHash {
    Sha256::digest(content).into()
}

/// The version of an index a plugin contributes: of the version it gives and its whole
/// declaration (`declaration`, its JSON), so a change to either starts the index over.
pub fn contribution_version(version: u32, declaration: &[u8]) -> u32 {
    let mut declared = version.to_le_bytes().to_vec();
    declared.extend_from_slice(declaration);
    let hash = hash(&declared);
    u32::from_le_bytes([hash[0], hash[1], hash[2], hash[3]])
}

#[derive(Debug)]
pub struct ContentCache {
    path: PathBuf,
    max_bytes: u64,
    /// Where each record's entries are in the file: offset and length.
    places: HashMap<ContentHash, (u64, usize)>,
    /// Records not written yet, their entries encoded.
    pending: HashMap<ContentHash, Vec<u8>>,
    len: u64,
}

impl ContentCache {
    /// A cache at `path` that has not read its file.
    pub fn empty(path: &Path, max_bytes: u64) -> Self {
        Self {
            path: path.to_path_buf(),
            max_bytes,
            places: HashMap::new(),
            pending: HashMap::new(),
            len: 0,
        }
    }

    /// The cache at `path`; a file that cannot be read is started over.
    pub fn open(path: &Path, max_bytes: u64) -> Result<Self> {
        let mut cache = Self::empty(path, max_bytes);
        match fs::read(path) {
            Ok(bytes) => {
                if cache.scan(&bytes).is_err() {
                    cache.places.clear();
                    cache.reset()?;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => cache.reset()?,
            Err(e) => return Err(io_error(path, &e)),
        }
        Ok(cache)
    }

    /// The number of contents known.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.places.len()
            + self
                .pending
                .keys()
                .filter(|h| !self.places.contains_key(*h))
                .count()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// What the index found in the content of `hash`, if it read it before.
    pub fn get(&self, hash: &ContentHash) -> Result<Option<Entries>> {
        if let Some(encoded) = self.pending.get(hash) {
            return decode(encoded).map(Some);
        }
        let Some(&(offset, len)) = self.places.get(hash) else {
            return Ok(None);
        };
        let mut file = File::open(&self.path).map_err(|e| io_error(&self.path, &e))?;
        let mut encoded = vec![0; len];
        file.seek(SeekFrom::Start(offset))
            .and_then(|_| file.read_exact(&mut encoded))
            .map_err(|e| io_error(&self.path, &e))?;
        decode(&encoded).map(Some)
    }

    /// Remembers what the index found in the content of `hash`.
    pub fn put(&mut self, hash: ContentHash, entries: &Entries) {
        if !self.places.contains_key(&hash) {
            self.pending.insert(hash, encode(entries));
        }
    }

    /// Writes the new records, and trims the file when it grew past its limit.
    pub fn flush(&mut self) -> Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let mut out = Vec::new();
        let mut places = Vec::new();
        for (hash, encoded) in self.pending.drain() {
            let start = out.len();
            out.extend_from_slice(&hash);
            varint::put(&mut out, encoded.len() as u64);
            let at = self.len + out.len() as u64;
            out.extend_from_slice(&encoded);
            let sum = crc32fast::hash(&out[start..]);
            out.extend_from_slice(&sum.to_le_bytes());
            places.push((hash, (at, encoded.len())));
        }
        let mut file = OpenOptions::new()
            .append(true)
            .open(&self.path)
            .map_err(|e| io_error(&self.path, &e))?;
        file.write_all(&out)
            .and_then(|()| file.sync_data())
            .map_err(|e| io_error(&self.path, &e))?;
        self.len += out.len() as u64;
        self.places.extend(places);
        if self.len > self.max_bytes {
            self.trim()?;
        }
        Ok(())
    }

    /// Reads the records of the file's `bytes`; a record cut short at the end is cut off.
    fn scan(&mut self, bytes: &[u8]) -> Result<()> {
        let mut reader = Reader::new(bytes);
        if reader.take(MAGIC.len())? != MAGIC || reader.u32_le()? != VERSION {
            return Err(corrupt("cache"));
        }
        let mut good = PREAMBLE as usize;
        while reader.remaining() > 0 {
            let Ok((hash, at, len)) = read_record(&mut reader, bytes) else {
                break;
            };
            self.places.insert(hash, (at as u64, len));
            good = reader.offset_in(bytes);
        }
        if good < bytes.len() {
            let file = OpenOptions::new()
                .write(true)
                .open(&self.path)
                .map_err(|e| io_error(&self.path, &e))?;
            file.set_len(good as u64)
                .map_err(|e| io_error(&self.path, &e))?;
        }
        self.len = good as u64;
        Ok(())
    }

    /// Keeps the newest records, up to half the limit.
    fn trim(&mut self) -> Result<()> {
        let bytes = fs::read(&self.path).map_err(|e| io_error(&self.path, &e))?;
        let mut reader = Reader::new(&bytes);
        reader.take(PREAMBLE as usize)?;
        let mut records = Vec::new();
        while reader.remaining() > 0 {
            let start = reader.offset_in(&bytes);
            read_record(&mut reader, &bytes)?;
            records.push(start..reader.offset_in(&bytes));
        }
        let budget = self.max_bytes / 2;
        let mut kept = 0u64;
        let first = records
            .iter()
            .rposition(|range| {
                kept += range.len() as u64;
                kept > budget
            })
            .map_or(0, |at| at + 1);
        let mut out = preamble();
        for range in &records[first..] {
            out.extend_from_slice(&bytes[range.clone()]);
        }
        write_file(&self.path, &out)?;
        self.places.clear();
        self.scan(&out)
    }

    fn reset(&mut self) -> Result<()> {
        write_file(&self.path, &preamble())?;
        self.len = PREAMBLE;
        Ok(())
    }
}

fn preamble() -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&VERSION.to_le_bytes());
    out
}

/// A record: its hash, and the offset and length of its entries.
fn read_record(reader: &mut Reader<'_>, bytes: &[u8]) -> Result<(ContentHash, usize, usize)> {
    let start = reader.offset_in(bytes);
    let mut hash = [0; 32];
    hash.copy_from_slice(reader.take(32)?);
    let len = reader.len()?;
    let at = reader.offset_in(bytes);
    reader.take(len)?;
    let end = reader.offset_in(bytes);
    if crc32fast::hash(&bytes[start..end]) != reader.u32_le()? {
        return Err(Error::new("index.segment.checksum"));
    }
    Ok((hash, at, len))
}

fn encode(entries: &Entries) -> Vec<u8> {
    let mut out = Vec::new();
    varint::put(&mut out, entries.len() as u64);
    for (key, value) in entries {
        varint::put_bytes(&mut out, key);
        varint::put_bytes(&mut out, value);
    }
    out
}

fn decode(bytes: &[u8]) -> Result<Entries> {
    let mut reader = Reader::new(bytes);
    let count = reader.len()?;
    if count > reader.remaining() {
        return Err(corrupt("cache-entries"));
    }
    let mut entries = Entries::new();
    for _ in 0..count {
        let key = reader.bytes()?.to_vec();
        entries.insert(key, reader.bytes()?.to_vec());
    }
    Ok(entries)
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("index.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

#[cfg(test)]
#[path = "content_cache_test.rs"]
mod tests;
