//! Writing and reading segments.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use devforge_base::{Error, FileId, Result};
use fst::{IntoStreamer, Streamer};
use roaring::RoaringBitmap;

use crate::postings::{self, Postings};
use crate::varint::{self, Reader, corrupt};

/// The first bytes of a segment file.
pub const MAGIC: &[u8; 8] = b"DFIDXSEG";
/// The version of the segment format this code writes and reads.
pub const FORMAT_VERSION: u32 = 2;

/// Which index wrote a segment, and with what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentHeader {
    /// The index, such as `java.classes`.
    pub index: String,
    /// The version of the index's keys and values; another version reads nothing of it.
    pub index_version: u32,
    /// The version of the platform that wrote the segment.
    pub platform: String,
}

/// A segment in the making: what an index found in some files, in memory until written.
#[derive(Debug, Clone)]
pub struct SegmentWriter {
    header: SegmentHeader,
    /// Each key once, with its number in `keys`.
    numbers: HashMap<Vec<u8>, u32>,
    keys: Vec<Vec<u8>>,
    /// `(key number, file, value)` as recorded; a later one for the same key and file wins.
    entries: Vec<(u32, u32, Vec<u8>)>,
    files: RoaringBitmap,
}

impl SegmentWriter {
    pub fn new(header: SegmentHeader) -> Self {
        Self {
            header,
            numbers: HashMap::new(),
            keys: Vec::new(),
            entries: Vec::new(),
            files: RoaringBitmap::new(),
        }
    }

    /// Notes that the segment holds all the index knows of `file`, which may hold no key.
    pub fn add_file(&mut self, file: FileId) {
        self.files.insert(file.raw());
    }

    /// Records that `file` holds `key` with `value`, replacing a value it had for the key.
    pub fn insert(&mut self, key: &[u8], file: FileId, value: &[u8]) {
        self.files.insert(file.raw());
        let number = match self.numbers.get(key) {
            Some(number) => *number,
            None => {
                let number = u32::try_from(self.keys.len()).unwrap_or(u32::MAX);
                self.numbers.insert(key.to_vec(), number);
                self.keys.push(key.to_vec());
                number
            }
        };
        self.entries.push((number, file.raw(), value.to_vec()));
    }

    /// The number of keys.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The segment file's bytes.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        // Keys in byte order, each with its rank.
        let mut order: Vec<u32> = (0..u32::try_from(self.keys.len()).unwrap_or(u32::MAX)).collect();
        order.sort_unstable_by(|a, b| self.keys[*a as usize].cmp(&self.keys[*b as usize]));
        let mut rank = vec![0u32; order.len()];
        for (at, number) in order.iter().enumerate() {
            rank[*number as usize] = u32::try_from(at).unwrap_or(u32::MAX);
        }
        // Entries by key rank with a counting sort, which keeps them in the order recorded.
        let mut starts = vec![0usize; order.len() + 1];
        for (number, _, _) in &self.entries {
            starts[rank[*number as usize] as usize + 1] += 1;
        }
        for at in 1..starts.len() {
            starts[at] += starts[at - 1];
        }
        let mut next = starts.clone();
        let mut sorted = vec![(0u32, 0usize); self.entries.len()];
        for (at, (number, file, _)) in self.entries.iter().enumerate() {
            let slot = &mut next[rank[*number as usize] as usize];
            sorted[*slot] = (*file, at);
            *slot += 1;
        }
        let mut builder = Builder::new(&self.header, &self.files);
        for (key, bounds) in starts.windows(2).enumerate() {
            let group = &mut sorted[bounds[0]..bounds[1]];
            // Files are mostly recorded in order already; a stable sort keeps the order recorded
            // within a file, so the last value of a key and file comes last.
            if !group.windows(2).all(|w| w[0].0 < w[1].0) {
                group.sort_by_key(|e| e.0);
            }
            let group = &*group;
            let last_of_file = group
                .iter()
                .enumerate()
                .filter(|(at, e)| group.get(at + 1).is_none_or(|next| next.0 != e.0))
                .map(|(_, e)| (e.0, self.entries[e.1].2.as_slice()));
            builder.add(&self.keys[order[key] as usize], last_of_file)?;
        }
        builder.finish()
    }

    /// Writes the segment to `path`: to a file beside it first, which then takes its name, so
    /// that `path` holds either nothing or the whole segment.
    pub fn write(&self, path: &Path) -> Result<()> {
        write_file(path, &self.to_bytes()?)
    }
}

/// Puts a segment's bytes together, its keys added in order.
pub(crate) struct Builder {
    out: Vec<u8>,
    keys: fst::MapBuilder<Vec<u8>>,
    lists: Vec<u8>,
}

impl Builder {
    pub(crate) fn new(header: &SegmentHeader, files: &RoaringBitmap) -> Self {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        varint::put_bytes(&mut out, header.index.as_bytes());
        varint::put(&mut out, u64::from(header.index_version));
        varint::put_bytes(&mut out, header.platform.as_bytes());
        let mut bitmap = Vec::with_capacity(files.serialized_size());
        // Writing to a vector does not fail.
        let _ = files.serialize_into(&mut bitmap);
        varint::put_bytes(&mut out, &bitmap);
        Self {
            out,
            keys: fst::MapBuilder::memory(),
            lists: Vec::new(),
        }
    }

    /// Adds `key`, after the keys added before it, held by `entries` (ascending by file).
    pub(crate) fn add<'a>(
        &mut self,
        key: &[u8],
        entries: impl Iterator<Item = (u32, &'a [u8])> + Clone,
    ) -> Result<()> {
        self.keys
            .insert(key, self.lists.len() as u64)
            .map_err(fst_error)?;
        postings::encode(&mut self.lists, entries);
        Ok(())
    }

    /// The bytes, ending with the checksum of all before it.
    pub(crate) fn finish(self) -> Result<Vec<u8>> {
        let Self {
            mut out,
            keys,
            lists,
        } = self;
        let keys = keys.into_inner().map_err(fst_error)?;
        varint::put_bytes(&mut out, &keys);
        varint::put_bytes(&mut out, &lists);
        let sum = crc32fast::hash(&out);
        out.extend_from_slice(&sum.to_le_bytes());
        Ok(out)
    }
}

/// Writes `bytes` to `path` through a file beside it that then takes its name.
pub(crate) fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".partial");
    let partial = Path::new(&partial);
    let written = File::create(partial)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(partial, path));
    written.map_err(|e| {
        let _ = fs::remove_file(partial);
        io_error(path, &e)
    })
}

/// The bytes of a segment: a memory map of its file, or bytes in memory.
enum Backing {
    Mapped(memmap2::Mmap),
    Owned(Vec<u8>),
}

impl AsRef<[u8]> for Backing {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Mapped(map) => map,
            Self::Owned(bytes) => bytes,
        }
    }
}

/// A part of a segment's bytes.
#[derive(Clone)]
struct Slice {
    backing: Arc<Backing>,
    start: usize,
    end: usize,
}

impl AsRef<[u8]> for Slice {
    fn as_ref(&self) -> &[u8] {
        &(*self.backing).as_ref()[self.start..self.end]
    }
}

/// A segment read back: its keys and their posting lists.
pub struct Segment {
    header: SegmentHeader,
    files: RoaringBitmap,
    keys: fst::Map<Slice>,
    lists: Slice,
}

impl std::fmt::Debug for Segment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Segment")
            .field("header", &self.header)
            .field("files", &self.files.len())
            .field("keys", &self.keys.len())
            .finish_non_exhaustive()
    }
}

impl Segment {
    /// Maps the segment file at `path`.
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|e| io_error(path, &e))?;
        let len = file.metadata().map_err(|e| io_error(path, &e))?.len();
        if len < (MAGIC.len() + 8) as u64 {
            return Err(corrupt("truncated"));
        }
        Self::parse(Arc::new(Backing::Mapped(map(&file, path)?)))
    }

    /// A segment from the bytes of its file.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        Self::parse(Arc::new(Backing::Owned(bytes)))
    }

    fn parse(backing: Arc<Backing>) -> Result<Self> {
        let all = (*backing).as_ref();
        if all.len() < MAGIC.len() + 8 || &all[..MAGIC.len()] != MAGIC {
            return Err(corrupt("magic"));
        }
        let (whole, sum) = all.split_at(all.len() - 4);
        let mut reader = Reader::new(whole);
        if reader.take(MAGIC.len())? != MAGIC {
            return Err(corrupt("magic"));
        }
        let version = reader.u32_le()?;
        if version != FORMAT_VERSION {
            return Err(Error::new("index.segment.format").with("version", u64::from(version)));
        }
        if crc32fast::hash(whole).to_le_bytes() != sum {
            return Err(Error::new("index.segment.checksum"));
        }
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).map_err(|_| corrupt("header"));
        let index = text(reader.bytes()?)?;
        let index_version = reader.u32_varint()?;
        let platform = text(reader.bytes()?)?;
        let files =
            RoaringBitmap::deserialize_from(reader.bytes()?).map_err(|_| corrupt("files"))?;
        let section = |reader: &mut Reader<'_>| -> Result<(usize, usize)> {
            let len = reader.len()?;
            let start = reader.offset_in(whole);
            reader.take(len)?;
            Ok((start, start + len))
        };
        let (keys_start, keys_end) = section(&mut reader)?;
        let (lists_start, lists_end) = section(&mut reader)?;
        if reader.remaining() != 0 {
            return Err(corrupt("trailing"));
        }
        let slice = |start, end| Slice {
            backing: Arc::clone(&backing),
            start,
            end,
        };
        let keys = fst::Map::new(slice(keys_start, keys_end)).map_err(|_| corrupt("keys"))?;
        Ok(Self {
            header: SegmentHeader {
                index,
                index_version,
                platform,
            },
            files,
            keys,
            lists: slice(lists_start, lists_end),
        })
    }

    /// The key map, for walking several segments' keys together.
    pub(crate) fn keys(&self) -> &fst::Map<impl AsRef<[u8]>> {
        &self.keys
    }

    /// The posting list at `at` of the postings.
    pub(crate) fn postings_at(&self, at: u64) -> Result<Postings> {
        self.postings(at)
    }

    pub fn header(&self) -> &SegmentHeader {
        &self.header
    }

    /// The files whose index data the segment holds.
    pub fn files(&self) -> &RoaringBitmap {
        &self.files
    }

    /// The number of keys.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The posting list of `key`, if any file holds it.
    pub fn get(&self, key: &[u8]) -> Result<Option<Postings>> {
        self.keys.get(key).map(|at| self.postings(at)).transpose()
    }

    /// Calls `visit` with each key starting with `prefix` and its posting list, in key order,
    /// until it breaks.
    pub fn scan_prefix(
        &self,
        prefix: &[u8],
        visit: impl FnMut(&[u8], Postings) -> ControlFlow<()>,
    ) -> Result<()> {
        self.scan_range(prefix, after_prefix(prefix).as_deref(), visit)
    }

    /// Calls `visit` with each key from `start` (included) to `end` (excluded, or the last key
    /// when `None`) and its posting list, in key order, until it breaks.
    pub fn scan_range(
        &self,
        start: &[u8],
        end: Option<&[u8]>,
        mut visit: impl FnMut(&[u8], Postings) -> ControlFlow<()>,
    ) -> Result<()> {
        let mut range = self.keys.range().ge(start);
        if let Some(end) = end {
            range = range.lt(end);
        }
        let mut stream = range.into_stream();
        while let Some((key, at)) = stream.next() {
            if visit(key, self.postings(at)?).is_break() {
                break;
            }
        }
        Ok(())
    }

    fn postings(&self, at: u64) -> Result<Postings> {
        let lists = self.lists.as_ref();
        let at = usize::try_from(at).map_err(|_| corrupt("postings-offset"))?;
        let list = lists.get(at..).ok_or_else(|| corrupt("postings-offset"))?;
        postings::decode(&mut Reader::new(list))
    }
}

/// The first key after every key starting with `prefix`; none when no key comes after them.
fn after_prefix(prefix: &[u8]) -> Option<Vec<u8>> {
    let mut end = prefix.to_vec();
    while let Some(last) = end.pop() {
        if last < u8::MAX {
            end.push(last + 1);
            return Some(end);
        }
    }
    None
}

#[allow(unsafe_code)]
fn map(file: &File, path: &Path) -> Result<memmap2::Mmap> {
    // SAFETY: segment files are written once, beside their final name and then renamed into
    // place, and never changed after: a segment is replaced by writing a new file. The map is
    // only read. Only something else writing into the index directory could change the bytes
    // under it.
    unsafe { memmap2::Mmap::map(file) }.map_err(|e| io_error(path, &e))
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("index.segment.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

fn fst_error(error: fst::Error) -> Error {
    Error::new("index.segment.keys").with("reason", error.to_string())
}

#[cfg(test)]
#[path = "segment_test.rs"]
mod tests;
