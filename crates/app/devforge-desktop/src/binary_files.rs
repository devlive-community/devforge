//! Files that are not text. The page is told so instead of getting them as a document
//! (`document.binary`), and reads their bytes in parts: `files/bytes {path, from, length}` →
//! `{size, modified, data}` (`modified` in milliseconds, `data` in base64).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use devforge_base::{Error, Result};
use devforge_protocol::Router;
use serde::Deserialize;
use serde_json::json;

use crate::sessions::from_value;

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
    let marked = || MARKS.iter().any(|mark| start.starts_with(mark));
    if known || (start.contains(&0) && !marked()) {
        return Err(Error::new("document.binary")
            .with("path", path.display().to_string())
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

/// Adds `files/bytes` to `router`.
pub fn serve(router: &mut Router) -> Result<()> {
    router.request("files/bytes", |params, _context| {
        let params: BytesParams = from_value(params)?;
        let path = Path::new(&params.path);
        let modified = modified(path);
        let (size, bytes) = part(path, params.from, params.length)?;
        Ok(json!({ "size": size, "modified": modified, "data": BASE64.encode(bytes) }))
    })?;
    Ok(())
}

#[cfg(test)]
#[path = "binary_files_test.rs"]
mod tests;
