//! The ids of a project's files in its indexes, kept across runs: segments hold ids, so a path
//! must come back with the id it had.
//!
//! Kept as `paths`: the magic `DFIDXPTH` and its version (`u32`), then one record per id in
//! order, each a `varint` length, the path as UTF-8 and the CRC-32 of the two. New ids are
//! written by [`PathIds::flush`], which callers run before an id reaches a segment; a record cut
//! short at the end is dropped.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use devforge_base::{Error, FileId, Result};

use crate::segment::write_file;
use crate::varint::{self, Reader, corrupt};

pub const PATHS: &str = "paths";
const MAGIC: &[u8; 8] = b"DFIDXPTH";
const VERSION: u32 = 1;

#[derive(Debug)]
pub struct PathIds {
    file: PathBuf,
    paths: Vec<PathBuf>,
    ids: HashMap<PathBuf, FileId>,
    /// Ids from here on are not written yet.
    written: usize,
}

impl PathIds {
    /// The ids kept in `file`; `index.paths-unreadable` when the file is there but broken.
    pub fn open(file: &Path) -> Result<Self> {
        let mut table = Self {
            file: file.to_path_buf(),
            paths: Vec::new(),
            ids: HashMap::new(),
            written: 0,
        };
        let bytes = match fs::read(file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut out = MAGIC.to_vec();
                out.extend_from_slice(&VERSION.to_le_bytes());
                write_file(file, &out)?;
                return Ok(table);
            }
            Err(e) => return Err(io_error(file, &e)),
        };
        let mut reader = Reader::new(&bytes);
        let head = reader.take(MAGIC.len()).and_then(|magic| {
            let version = reader.u32_le()?;
            (magic == MAGIC && version == VERSION)
                .then_some(())
                .ok_or_else(|| corrupt("paths"))
        });
        if head.is_err() {
            return Err(Error::new("index.paths-unreadable"));
        }
        let mut good = reader.offset_in(&bytes);
        while reader.remaining() > 0 {
            let start = reader.offset_in(&bytes);
            let Ok(path) = reader.bytes() else {
                break;
            };
            let end = reader.offset_in(&bytes);
            let Ok(sum) = reader.u32_le() else {
                break;
            };
            let Ok(text) = std::str::from_utf8(path) else {
                break;
            };
            if crc32fast::hash(&bytes[start..end]) != sum {
                break;
            }
            table.push(PathBuf::from(text));
            good = reader.offset_in(&bytes);
        }
        if good < bytes.len() {
            OpenOptions::new()
                .write(true)
                .open(file)
                .and_then(|f| f.set_len(good as u64))
                .map_err(|e| io_error(file, &e))?;
        }
        table.written = table.paths.len();
        Ok(table)
    }

    fn push(&mut self, path: PathBuf) -> FileId {
        let id = FileId::new(u32::try_from(self.paths.len()).unwrap_or(u32::MAX));
        self.ids.insert(path.clone(), id);
        self.paths.push(path);
        id
    }

    /// The id of `path`, given one when it has none.
    pub fn intern(&mut self, path: &Path) -> FileId {
        match self.ids.get(path) {
            Some(id) => *id,
            None => self.push(path.to_path_buf()),
        }
    }

    pub fn get(&self, path: &Path) -> Option<FileId> {
        self.ids.get(path).copied()
    }

    pub fn path(&self, id: FileId) -> Option<&Path> {
        self.paths.get(id.index()).map(PathBuf::as_path)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.paths.len()
    }

    /// Writes the ids given since the last time.
    pub fn flush(&mut self) -> Result<()> {
        if self.written == self.paths.len() {
            return Ok(());
        }
        let mut out = Vec::new();
        for path in &self.paths[self.written..] {
            let start = out.len();
            varint::put_bytes(&mut out, path.to_string_lossy().as_bytes());
            let sum = crc32fast::hash(&out[start..]);
            out.extend_from_slice(&sum.to_le_bytes());
        }
        let mut file = OpenOptions::new()
            .append(true)
            .open(&self.file)
            .map_err(|e| io_error(&self.file, &e))?;
        file.write_all(&out)
            .and_then(|()| file.sync_data())
            .map_err(|e| io_error(&self.file, &e))?;
        self.written = self.paths.len();
        Ok(())
    }
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("index.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

#[cfg(test)]
#[path = "paths_test.rs"]
mod tests;
