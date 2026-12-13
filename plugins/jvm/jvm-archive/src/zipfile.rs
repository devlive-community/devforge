//! A zip archive read from several threads: the entry names are listed once, and entries are
//! read one at a time.

use std::fs::File;
use std::io::{self, Cursor, Read, Seek};
use std::path::Path;
use std::sync::Mutex;

use devforge_base::{Error, Result};
use zip::ZipArchive;

trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

/// The error of a file that cannot be read.
pub fn io_error(error: &io::Error, path: &Path) -> Error {
    let code = if error.kind() == io::ErrorKind::NotFound {
        "jvm.archive.not-found"
    } else {
        "jvm.archive.io"
    };
    Error::new(code)
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// The error of an archive that holds what cannot be.
pub fn malformed(reason: impl Into<String>) -> Error {
    Error::new("jvm.archive.malformed").with("reason", reason.into())
}

pub struct Zip {
    archive: Mutex<ZipArchive<Box<dyn ReadSeek>>>,
    /// The names of the files, not of directories, in the order of the archive.
    names: Vec<String>,
}

impl std::fmt::Debug for Zip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Zip")
            .field("entries", &self.names.len())
            .finish_non_exhaustive()
    }
}

impl Zip {
    /// The zip archive of the file at `path`; data before the zip is found and skipped.
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(|e| io_error(&e, path))?;
        Self::new(Box::new(file))
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        Self::new(Box::new(Cursor::new(bytes)))
    }

    fn new(reader: Box<dyn ReadSeek>) -> Result<Self> {
        let mut archive = ZipArchive::new(reader).map_err(|e| malformed(e.to_string()))?;
        let mut names = Vec::with_capacity(archive.len());
        for index in 0..archive.len() {
            let entry = archive
                .by_index_raw(index)
                .map_err(|e| malformed(e.to_string()))?;
            if !entry.is_dir() {
                let name = entry.name().map_err(|e| malformed(e.to_string()))?;
                names.push(name.into_owned());
            }
        }
        Ok(Self {
            archive: Mutex::new(archive),
            names,
        })
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// The bytes of the entry `name`, none when there is no such file.
    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let mut archive = self
            .archive
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut entry = match archive.by_name(name) {
            Ok(entry) if entry.is_file() => entry,
            Ok(_) | Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(e) => return Err(malformed(e.to_string())),
        };
        let mut bytes = Vec::with_capacity(usize::try_from(entry.size()).unwrap_or(0).min(1 << 26));
        entry
            .read_to_end(&mut bytes)
            .map_err(|e| malformed(e.to_string()))?;
        Ok(Some(bytes))
    }
}
