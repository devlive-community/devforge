//! Records kept as JSON lines in a folder: `shadow.jsonl`, and the files it was rotated to
//! (`shadow.1.jsonl` the newest of them), so the folder never grows past a bound.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::record::Record;

/// The file records are appended to.
const CURRENT: &str = "shadow.jsonl";

/// Where records are written.
#[derive(Debug)]
pub struct Log {
    dir: PathBuf,
    /// The size past which the current file is rotated.
    max_bytes: u64,
    /// How many rotated files are kept.
    keep: usize,
    /// One writer at a time: records come from several threads.
    writing: Mutex<()>,
}

impl Log {
    /// A log in `dir` (made when the first record is written), its current file rotated past
    /// 4 MiB and 4 rotated files kept.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self::with_limits(dir, 4 * 1024 * 1024, 4)
    }

    pub fn with_limits(dir: impl Into<PathBuf>, max_bytes: u64, keep: usize) -> Self {
        Self {
            dir: dir.into(),
            max_bytes,
            keep,
            writing: Mutex::new(()),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn rotated(&self, index: usize) -> PathBuf {
        self.dir.join(format!("shadow.{index}.jsonl"))
    }

    /// Appends `record`, rotating the current file first when it is full.
    pub fn write(&self, record: &Record) -> io::Result<()> {
        let _turn = self.writing.lock().unwrap_or_else(|p| p.into_inner());
        fs::create_dir_all(&self.dir)?;
        let current = self.dir.join(CURRENT);
        if fs::metadata(&current).is_ok_and(|meta| meta.len() >= self.max_bytes) {
            self.rotate(&current)?;
        }
        let mut line = serde_json::to_vec(record).map_err(io::Error::other)?;
        line.push(b'\n');
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&current)?;
        file.write_all(&line)
    }

    fn rotate(&self, current: &Path) -> io::Result<()> {
        if self.keep == 0 {
            return fs::remove_file(current);
        }
        let _ = fs::remove_file(self.rotated(self.keep));
        for index in (1..self.keep).rev() {
            let from = self.rotated(index);
            if from.exists() {
                fs::rename(&from, self.rotated(index + 1))?;
            }
        }
        fs::rename(current, self.rotated(1))
    }
}

/// The records kept in `dir`, oldest first, and how many lines did not read as one. A folder
/// that does not exist has none.
pub fn read_dir(dir: &Path) -> io::Result<(Vec<Record>, usize)> {
    let mut files: Vec<(usize, PathBuf)> = Vec::new();
    let listing = match fs::read_dir(dir) {
        Ok(listing) => listing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
        Err(error) => return Err(error),
    };
    for entry in listing.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // Oldest first: the highest rotated number, then down to the current file (0).
        let order = if name == CURRENT {
            Some(0)
        } else {
            name.strip_prefix("shadow.")
                .and_then(|rest| rest.strip_suffix(".jsonl"))
                .and_then(|index| index.parse().ok())
        };
        if let Some(order) = order {
            files.push((order, entry.path()));
        }
    }
    files.sort_by_key(|file| std::cmp::Reverse(file.0));
    let (mut records, mut unreadable) = (Vec::new(), 0);
    for (_, path) in files {
        for line in BufReader::new(File::open(&path)?).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str(&line) {
                Ok(record) => records.push(record),
                Err(_) => unreadable += 1,
            }
        }
    }
    Ok((records, unreadable))
}

#[cfg(test)]
#[path = "log_test.rs"]
mod tests;
