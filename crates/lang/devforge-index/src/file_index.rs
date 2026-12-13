//! One file-based index on disk: its segments, the files changed since the last segment (in
//! memory), and a manifest naming the segments in order.
//!
//! An index lives in a directory of its own:
//!
//! - `index.manifest`: the magic `DFIDXMAN`, the manifest version (`u32`), the index id and
//!   version, the number the next segment takes, the segment file names oldest first, the
//!   files removed since the segments were last merged (a roaring bitmap), and the CRC-32 of
//!   all before it. It is written beside its name and renamed into place, so the segments it
//!   names are always whole;
//! - `<n>.seg`: the segments (see the crate's documentation);
//! - `content.cache`: what the index found in each content it read, by the content's hash
//!   (see [`crate::content_cache`]).
//!
//! A file indexed again is written to a new segment, which covers it and so hides what older
//! segments hold of it; a removed file is covered with no keys. When there are more segments
//! than [`Options::max_segments`], they are merged into one, without the removed files.
//!
//! A directory whose manifest is missing, broken, of another index version, or names a
//! segment that cannot be read is emptied: the index starts over and
//! [`FileIndex::needs_full_build`] tells that every file must be indexed again.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use devforge_base::{Error, FileId, Result};
use roaring::RoaringBitmap;

use crate::content_cache::{CACHE, ContentCache, ContentHash};
use crate::merge::merge_to;
use crate::segment::{Segment, SegmentHeader, SegmentWriter, write_file};
use crate::varint::{self, Reader, corrupt};

/// The keys a file holds, each with its value.
pub type Entries = BTreeMap<Vec<u8>, Vec<u8>>;

const MANIFEST: &str = "index.manifest";
const MANIFEST_MAGIC: &[u8; 8] = b"DFIDXMAN";
const MANIFEST_VERSION: u32 = 1;

/// When an index writes and merges segments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Changed files kept in memory before they are written as a segment.
    pub flush_files: usize,
    /// Segments kept before they are merged into one.
    pub max_segments: usize,
    /// The size the content cache grows to before it drops its oldest records.
    pub max_cache_bytes: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            flush_files: 2000,
            max_segments: 8,
            max_cache_bytes: 256 * 1024 * 1024,
        }
    }
}

/// One file-based index.
#[derive(Debug)]
pub struct FileIndex {
    dir: PathBuf,
    header: SegmentHeader,
    options: Options,
    /// Oldest first, with their file names.
    segments: Vec<(String, Segment)>,
    /// Files changed since the last segment, with what they hold now.
    buffer: BTreeMap<u32, Entries>,
    /// Files removed since the segments were last merged.
    removed: RoaringBitmap,
    next: u64,
    full_build: bool,
    /// Shared with what computes entries on other threads (see [`FileIndex::content`]).
    content: Arc<RwLock<ContentCache>>,
}

impl FileIndex {
    /// The index of `header` stored in `dir`, made when missing.
    pub fn open(dir: &Path, header: SegmentHeader, options: Options) -> Result<Self> {
        fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
        let mut index = Self {
            dir: dir.to_path_buf(),
            header,
            options,
            segments: Vec::new(),
            buffer: BTreeMap::new(),
            removed: RoaringBitmap::new(),
            next: 0,
            full_build: false,
            content: Arc::new(RwLock::new(ContentCache::empty(
                &dir.join(CACHE),
                options.max_cache_bytes,
            ))),
        };
        if index.load().is_err() {
            index.segments.clear();
            index.removed = RoaringBitmap::new();
            index.next = 0;
            index.full_build = true;
        }
        index.clean()?;
        if index.full_build {
            index.write_manifest()?;
        }
        // After the manifest was checked: what another index version found is gone by now.
        index.content = Arc::new(RwLock::new(ContentCache::open(
            &dir.join(CACHE),
            options.max_cache_bytes,
        )?));
        Ok(index)
    }

    /// Whether the stored index was missing or unusable, so that every file must be indexed.
    pub fn needs_full_build(&self) -> bool {
        self.full_build
    }

    pub fn header(&self) -> &SegmentHeader {
        &self.header
    }

    /// The number of segments on disk.
    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    /// What the index found before in a content of hash `hash`, if it read one.
    pub fn cached(&self, hash: &ContentHash) -> Result<Option<Entries>> {
        read(&self.content).get(hash)
    }

    /// The content cache, for computing entries on other threads while the index changes.
    pub(crate) fn content(&self) -> &Arc<RwLock<ContentCache>> {
        &self.content
    }

    /// Remembers what the index found in a content of hash `hash`.
    pub fn remember(&mut self, hash: ContentHash, entries: &Entries) {
        write(&self.content).put(hash, entries);
    }

    /// Records what `file` holds now, replacing what it held.
    pub fn update(&mut self, file: FileId, entries: Entries) -> Result<()> {
        self.put(file, entries);
        self.flush_if_full()
    }

    /// Forgets `file`.
    pub fn remove(&mut self, file: FileId) -> Result<()> {
        self.put_removed(file);
        self.flush_if_full()
    }

    /// [`FileIndex::update`] without writing a full buffer: see [`FileIndex::is_full`].
    pub(crate) fn put(&mut self, file: FileId, entries: Entries) {
        self.removed.remove(file.raw());
        self.buffer.insert(file.raw(), entries);
    }

    /// [`FileIndex::remove`] without writing a full buffer.
    pub(crate) fn put_removed(&mut self, file: FileId) {
        self.removed.insert(file.raw());
        self.buffer.insert(file.raw(), Entries::new());
    }

    /// Whether enough files changed to be written as a segment.
    pub(crate) fn is_full(&self) -> bool {
        self.buffer.len() >= self.options.flush_files
    }

    fn flush_if_full(&mut self) -> Result<()> {
        if self.is_full() {
            self.flush()?;
        }
        Ok(())
    }

    /// Writes the changed files as a segment, and merges the segments when there are too many.
    pub fn flush(&mut self) -> Result<()> {
        write(&self.content).flush()?;
        if self.buffer.is_empty() {
            return Ok(());
        }
        let mut writer = SegmentWriter::new(self.header.clone());
        for (file, entries) in &self.buffer {
            writer.add_file(FileId::new(*file));
            for (key, value) in entries {
                writer.insert(key, FileId::new(*file), value);
            }
        }
        let name = self.take_name();
        let path = self.dir.join(&name);
        writer.write(&path)?;
        let segment = Segment::open(&path)?;
        self.segments.push((name, segment));
        self.write_manifest()?;
        self.buffer.clear();
        if self.segments.len() > self.options.max_segments {
            self.compact()?;
        }
        Ok(())
    }

    /// Writes the changed files and merges every segment into one, without the removed files.
    pub fn compact(&mut self) -> Result<()> {
        if !self.buffer.is_empty() {
            let max = self.options.max_segments;
            self.options.max_segments = usize::MAX;
            let flushed = self.flush();
            self.options.max_segments = max;
            flushed?;
        }
        if self.segments.len() <= 1 && self.removed.is_empty() {
            return Ok(());
        }
        let name = self.take_name();
        let path = self.dir.join(&name);
        let sources: Vec<&Segment> = self.segments.iter().map(|(_, s)| s).collect();
        merge_to(&path, &self.header, &sources, &self.removed)?;
        let merged = Segment::open(&path)?;
        let old = std::mem::replace(&mut self.segments, vec![(name, merged)]);
        self.removed = RoaringBitmap::new();
        self.write_manifest()?;
        for (name, segment) in old {
            drop(segment);
            let _ = fs::remove_file(self.dir.join(name));
        }
        Ok(())
    }

    /// The files that hold `key`, each with its value, ascending by file.
    pub fn get(&self, key: &[u8]) -> Result<Vec<(FileId, Vec<u8>)>> {
        let mut found = Vec::new();
        let mut hidden = RoaringBitmap::new();
        for (file, entries) in &self.buffer {
            if let Some(value) = entries.get(key) {
                found.push((FileId::new(*file), value.clone()));
            }
            hidden.insert(*file);
        }
        for (_, segment) in self.segments.iter().rev() {
            if let Some(postings) = segment.get(key)? {
                found.extend(
                    postings
                        .iter()
                        .filter(|(file, _)| !hidden.contains(file.raw()))
                        .map(|(file, value)| (file, value.to_vec())),
                );
            }
            hidden |= segment.files();
        }
        found.sort_unstable_by_key(|(file, _)| *file);
        Ok(found)
    }

    /// Calls `visit` with each key starting with `prefix` and the files holding it (as
    /// [`FileIndex::get`] gives them), in key order, until it breaks.
    pub fn scan_prefix(
        &self,
        prefix: &[u8],
        mut visit: impl FnMut(&[u8], Vec<(FileId, Vec<u8>)>) -> ControlFlow<()>,
    ) -> Result<()> {
        let mut keys = BTreeSet::new();
        for entries in self.buffer.values() {
            keys.extend(
                entries
                    .range(prefix.to_vec()..)
                    .take_while(|(key, _)| key.starts_with(prefix))
                    .map(|(key, _)| key.clone()),
            );
        }
        for (_, segment) in &self.segments {
            segment.scan_prefix(prefix, |key, _| {
                keys.insert(key.to_vec());
                ControlFlow::Continue(())
            })?;
        }
        for key in keys {
            let files = self.get(&key)?;
            if !files.is_empty() && visit(&key, files).is_break() {
                break;
            }
        }
        Ok(())
    }

    /// Whether the index holds something of `file`: indexed and not removed since.
    pub fn holds(&self, file: FileId) -> bool {
        let raw = file.raw();
        if self.removed.contains(raw) {
            return false;
        }
        self.buffer.contains_key(&raw) || self.segments.iter().any(|(_, s)| s.files().contains(raw))
    }

    /// The files the index holds something of: indexed and not removed since.
    pub fn files(&self) -> RoaringBitmap {
        let mut files = self
            .segments
            .iter()
            .fold(RoaringBitmap::new(), |all, (_, s)| all | s.files());
        files.extend(self.buffer.keys().copied());
        files - &self.removed
    }

    fn take_name(&mut self) -> String {
        let name = format!("{}.seg", self.next);
        self.next += 1;
        name
    }

    fn load(&mut self) -> Result<()> {
        let path = self.dir.join(MANIFEST);
        let bytes = fs::read(&path).map_err(|e| io_error(&path, &e))?;
        if bytes.len() < MANIFEST_MAGIC.len() + 8
            || &bytes[..MANIFEST_MAGIC.len()] != MANIFEST_MAGIC
        {
            return Err(corrupt("manifest"));
        }
        let (body, sum) = bytes.split_at(bytes.len() - 4);
        if crc32fast::hash(body).to_le_bytes() != sum {
            return Err(Error::new("index.segment.checksum"));
        }
        let mut reader = Reader::new(&body[MANIFEST_MAGIC.len()..]);
        if reader.u32_le()? != MANIFEST_VERSION {
            return Err(corrupt("manifest-version"));
        }
        let index = reader.bytes()?;
        let version = reader.u32_varint()?;
        if index != self.header.index.as_bytes() || version != self.header.index_version {
            return Err(Error::new("index.segment.mismatch"));
        }
        self.next = reader.varint()?;
        let count = reader.len()?;
        if count > reader.remaining() {
            return Err(corrupt("manifest"));
        }
        let mut names = Vec::with_capacity(count);
        for _ in 0..count {
            let name = String::from_utf8(reader.bytes()?.to_vec()).map_err(|_| corrupt("name"))?;
            if !is_segment_name(&name) {
                return Err(corrupt("name"));
            }
            names.push(name);
        }
        self.removed =
            RoaringBitmap::deserialize_from(reader.bytes()?).map_err(|_| corrupt("removed"))?;
        if reader.remaining() != 0 {
            return Err(corrupt("trailing"));
        }
        for name in names {
            let segment = Segment::open(&self.dir.join(&name))?;
            let theirs = segment.header();
            if theirs.index != self.header.index || theirs.index_version != version {
                return Err(Error::new("index.segment.mismatch"));
            }
            self.segments.push((name, segment));
        }
        Ok(())
    }

    fn write_manifest(&self) -> Result<()> {
        let mut out = Vec::new();
        out.extend_from_slice(MANIFEST_MAGIC);
        out.extend_from_slice(&MANIFEST_VERSION.to_le_bytes());
        varint::put_bytes(&mut out, self.header.index.as_bytes());
        varint::put(&mut out, u64::from(self.header.index_version));
        varint::put(&mut out, self.next);
        varint::put(&mut out, self.segments.len() as u64);
        for (name, _) in &self.segments {
            varint::put_bytes(&mut out, name.as_bytes());
        }
        let mut removed = Vec::with_capacity(self.removed.serialized_size());
        // Writing to a vector does not fail.
        let _ = self.removed.serialize_into(&mut removed);
        varint::put_bytes(&mut out, &removed);
        let sum = crc32fast::hash(&out);
        out.extend_from_slice(&sum.to_le_bytes());
        write_file(&self.dir.join(MANIFEST), &out)
    }

    /// Deletes what the manifest does not name: segments of a write cut short, partial files.
    fn clean(&self) -> Result<()> {
        let listing = fs::read_dir(&self.dir).map_err(|e| io_error(&self.dir, &e))?;
        for entry in listing.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let named = self.segments.iter().any(|(n, _)| *n == name);
            let kept = (name == MANIFEST || name == CACHE) && !self.full_build;
            if kept || named {
                continue;
            }
            let path = entry.path();
            if path.is_file() {
                fs::remove_file(&path).map_err(|e| io_error(&path, &e))?;
            }
        }
        Ok(())
    }
}

/// The cache to read, even after a thread panicked holding it.
pub(crate) fn read(cache: &RwLock<ContentCache>) -> std::sync::RwLockReadGuard<'_, ContentCache> {
    cache
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn write(cache: &RwLock<ContentCache>) -> std::sync::RwLockWriteGuard<'_, ContentCache> {
    cache
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn is_segment_name(name: &str) -> bool {
    name.strip_suffix(".seg")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("index.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

#[cfg(test)]
#[path = "file_index_test.rs"]
mod tests;
