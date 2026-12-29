//! Files that are not text. The page is told so instead of getting them as a document
//! (`document.binary`), and reads their bytes in parts: `files/bytes {path, from, length}` →
//! `{size, modified, data}` (`modified` in milliseconds, `data` in base64). `path` may be that of
//! a file in an archive (`jar:///a.zip!/b.png`). `files/entries {path}` → `{root, entries}` lists
//! the files of an archive, `root` with a name after it being the path of one:
//! `[name, size, packed, [year, month, day, hour, minute] or null, locked]`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use devforge_base::{Error, Result};
use devforge_protocol::Router;
use devforge_vfs::{ArchiveFileSystem, FileKind, FileSystemProvider, Scheme, VfsPath};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::documents::requested_path;
use crate::sessions::{from_value, lock};

/// How much of a file tells whether it is text.
const LOOKED_AT: u64 = 8000;
/// What texts with zero bytes, or any, may start with: the marks of UTF-16 and UTF-8.
const MARKS: [&[u8]; 3] = [b"\xff\xfe", b"\xfe\xff", b"\xef\xbb\xbf"];
/// The most bytes given at once.
const MOST: u64 = 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BytesParams {
    path: String,
    from: u64,
    length: u64,
}

#[derive(Debug, Deserialize)]
struct EntriesParams {
    path: String,
}

fn unreadable(path: &Path, error: &std::io::Error) -> Error {
    Error::new("file.unreadable")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// The bytes of the file at `path` from `from` on, at most `length`, and the file's size.
fn part(path: &Path, from: u64, length: u64) -> Result<(u64, Vec<u8>)> {
    let failed = |error: std::io::Error| unreadable(path, &error);
    let about = std::fs::metadata(path).map_err(failed)?;
    // Reading a pipe or a device could wait forever.
    if !about.is_file() {
        return Err(Error::new("file.not-a-file").with("path", path.display().to_string()));
    }
    let mut file = File::open(path).map_err(failed)?;
    file.seek(SeekFrom::Start(from)).map_err(failed)?;
    let mut bytes = Vec::new();
    file.take(length.min(MOST))
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    Ok((about.len(), bytes))
}

/// Fails with `document.binary {path, size}` when the file at `path` is not text: it has a zero
/// byte near its start, and no mark of an encoding that would explain it, or its kind is `known`
/// to be none. One that cannot be read is left to whoever opens it.
pub fn refuse(path: &Path, known: bool) -> Result<()> {
    let Ok((size, start)) = part(path, 0, LOOKED_AT) else {
        return Ok(());
    };
    judge(&path.display().to_string(), size, &start, known)
}

fn judge(path: &str, size: u64, start: &[u8], known: bool) -> Result<()> {
    let marked = || MARKS.iter().any(|mark| start.starts_with(mark));
    if known || (start.contains(&0) && !marked()) {
        return Err(Error::new("document.binary")
            .with("path", path)
            .with("size", i64::try_from(size).unwrap_or(i64::MAX)));
    }
    Ok(())
}

/// When the file at `path` was last written, in milliseconds; 0 when that is not known.
fn modified(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|about| about.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|since| u64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}

/// A file of an archive, unpacked: it is asked for in parts, and now and then whether it changed.
#[derive(Debug, Clone)]
struct Unpacked {
    path: VfsPath,
    /// When the archive on disk was written.
    modified: u64,
    bytes: Arc<Vec<u8>>,
}

/// The bytes of files on disk and in archives.
#[derive(Debug)]
pub struct BinaryFiles {
    archives: Arc<ArchiveFileSystem>,
    last: Mutex<Option<Unpacked>>,
}

impl BinaryFiles {
    pub fn new(archives: Arc<ArchiveFileSystem>) -> Self {
        Self {
            archives,
            last: Mutex::default(),
        }
    }

    /// The file at `path` in an archive.
    fn unpacked(&self, path: &VfsPath) -> Result<Unpacked> {
        let outermost = path.path().split("!/").next().unwrap_or_default();
        let disk = VfsPath::new(Scheme::parse(Scheme::FILE)?, outermost)?;
        let modified = disk.to_local().map_or(0, |local| modified(&local));
        let known = lock(&self.last).clone();
        if let Some(known) = known.filter(|k| k.path == *path && k.modified == modified) {
            return Ok(known);
        }
        if self.archives.metadata(path)?.kind == FileKind::Directory {
            return Err(Error::new("file.not-a-file").with("path", path.to_string()));
        }
        let read = Unpacked {
            path: path.clone(),
            modified,
            bytes: Arc::new(self.archives.read(path)?),
        };
        *lock(&self.last) = Some(read.clone());
        Ok(read)
    }

    /// All bytes of the file at `path` in an archive.
    pub fn in_archive(&self, path: &VfsPath) -> Result<Arc<Vec<u8>>> {
        Ok(self.unpacked(path)?.bytes)
    }

    /// As [`refuse`], for the file at `path` in an archive.
    pub fn refuse(&self, path: &VfsPath, known: bool) -> Result<()> {
        let bytes = self.unpacked(path)?.bytes;
        let start = &bytes[..bytes.len().min(LOOKED_AT as usize)];
        judge(&path.to_string(), bytes.len() as u64, start, known)
    }

    fn part(&self, text: &str, from: u64, length: u64) -> Result<(u64, u64, Vec<u8>)> {
        if !text.starts_with("jar://") {
            let path = Path::new(text);
            let modified = modified(path);
            let (size, bytes) = part(path, from, length)?;
            return Ok((size, modified, bytes));
        }
        let file = self.unpacked(&requested_path(text)?)?;
        let at = |n: u64| usize::try_from(n).map_or(file.bytes.len(), |n| n.min(file.bytes.len()));
        let bytes = file.bytes[at(from)..at(from.saturating_add(length.min(MOST)))].to_vec();
        Ok((file.bytes.len() as u64, file.modified, bytes))
    }

    fn entries(&self, text: &str) -> Result<Value> {
        let archive = requested_path(text)?;
        let root = VfsPath::parse(&format!("jar://{}!/", archive.path()))?;
        let entries: Vec<Value> = self
            .archives
            .entries(&root)?
            .into_iter()
            .map(|e| json!([e.name, e.len, e.packed, e.modified, e.locked]))
            .collect();
        Ok(json!({ "root": root.to_string(), "entries": entries }))
    }

    /// Adds `files/bytes` and `files/entries` to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("files/bytes", move |params, _context| {
            let params: BytesParams = from_value(params)?;
            let (size, modified, bytes) = this.part(&params.path, params.from, params.length)?;
            Ok(json!({ "size": size, "modified": modified, "data": BASE64.encode(bytes) }))
        })?;
        let this = Arc::clone(self);
        router.request("files/entries", move |params, _context| {
            let params: EntriesParams = from_value(params)?;
            this.entries(&params.path)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "binary_files_test.rs"]
mod tests;
