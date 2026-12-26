//! A log file whose text stays on disk: only where every [`EVERY`]th line begins and the level
//! of each line are kept, so files larger than the memory can be looked at. What matches a
//! filter is kept as line numbers and goes on as the file grows.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use encoding_rs::GB18030;
use regex::Regex;
use serde::Serialize;

use crate::level::{HEAD, Level, level_of};

/// Lines between two whose places are kept.
const EVERY: usize = 128;
/// What is read of a file at once.
const PIECE: usize = 1 << 20;
/// Lines of a file at most: their numbers are kept in 32 bits.
const MOST_LINES: usize = u32::MAX as usize;
/// Bytes of a line that are shown, and searched.
pub const LONGEST: usize = 4000;
/// Marks a line that says its level itself, beside the level's number.
const OWN: u8 = 0x80;

/// A line as it is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Line {
    /// Its number in the file, from 0.
    pub line: usize,
    pub level: Level,
    pub text: String,
    /// Whether the end of a long line is left out.
    pub cut: bool,
}

/// Which lines are shown.
#[derive(Debug, Clone)]
pub struct Filter {
    /// The least level shown.
    pub least: Level,
    pub text: Option<Regex>,
}

#[derive(Debug)]
struct Matches {
    filter: Filter,
    lines: Vec<u32>,
    /// Lines looked at.
    seen: usize,
    /// Whether the last line with a level of its own is shown: what follows it is too.
    showing: bool,
}

#[derive(Debug)]
pub struct Log {
    pub path: PathBuf,
    file: File,
    /// Where lines 0, [`EVERY`], … begin.
    starts: Vec<u64>,
    levels: Vec<u8>,
    /// Bytes read into whole lines.
    read: u64,
    matches: Option<Matches>,
    /// Whether the last look at the file found nothing more to read.
    settled: bool,
}

fn io(path: &Path, error: &std::io::Error) -> Error {
    Error::new("logs.unreadable")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

/// `bytes` as text without the colors of a terminal: UTF-8, else the encoding of Chinese
/// Windows, else with what is unknown replaced.
fn shown(bytes: &[u8]) -> String {
    let text = if let Ok(text) = std::str::from_utf8(bytes) {
        text.to_string()
    } else {
        // The end may be within a character when a long line is cut.
        let valid = std::str::from_utf8(bytes).map_or_else(|e| e.valid_up_to(), str::len);
        if valid + 4 > bytes.len() && valid > 0 {
            String::from_utf8_lossy(&bytes[..valid]).into_owned()
        } else {
            GB18030
                .decode_without_bom_handling_and_without_replacement(bytes)
                .map_or_else(|| String::from_utf8_lossy(bytes).into_owned(), Into::into)
        }
    };
    if !text.contains('\u{1b}') {
        return text;
    }
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            plain.push(c);
        }
    }
    plain
}

impl Log {
    /// The file at `path`, nothing of it read yet.
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path).map_err(|e| io(path, &e))?;
        if !file.metadata().is_ok_and(|m| m.is_file()) {
            return Err(Error::new("logs.no-file").with("path", path.display().to_string()));
        }
        let mut head = Vec::new();
        file.by_ref()
            .take(4096)
            .read_to_end(&mut head)
            .map_err(|e| io(path, &e))?;
        if head.contains(&0) {
            return Err(Error::new("logs.binary").with("path", path.display().to_string()));
        }
        Ok(Self {
            path: path.to_path_buf(),
            file,
            starts: vec![0],
            levels: Vec::new(),
            read: 0,
            matches: None,
            settled: false,
        })
    }

    /// Whether the last look at the file found nothing more to read.
    pub fn settled(&self) -> bool {
        self.settled
    }

    pub fn lines(&self) -> usize {
        self.levels.len()
    }

    /// Bytes read so far.
    pub fn read(&self) -> u64 {
        self.read
    }

    /// The lines the filter shows; all without one.
    pub fn shown(&self) -> usize {
        self.matches
            .as_ref()
            .map_or(self.levels.len(), |m| m.lines.len())
    }

    /// Whether the file was looked through for the filter as far as it was read.
    pub fn filtered(&self) -> bool {
        self.matches
            .as_ref()
            .is_none_or(|m| m.seen == self.levels.len())
    }

    /// Reads on, a piece at most; whether anything came. A file that got shorter, or another in
    /// its place (logs are rotated), is read from the beginning: `true` with nothing read.
    pub fn grow(&mut self) -> Result<bool> {
        let grew = self.read_on()?;
        self.settled = !grew;
        Ok(grew)
    }

    fn read_on(&mut self) -> Result<bool> {
        let path = self.path.clone();
        let failed = |e: std::io::Error| io(&path, &e);
        let now = std::fs::metadata(&self.path).map_err(failed)?;
        let held = self.file.metadata().map_err(failed)?;
        if now.len() < self.read || !same_file(&now, &held) {
            let filter = self.matches.take().map(|m| m.filter);
            *self = Self::open(&self.path)?;
            self.filter(filter);
            return Ok(true);
        }
        if now.len() == self.read || self.levels.len() >= MOST_LINES - PIECE {
            return Ok(false);
        }
        let mut piece = vec![0; PIECE];
        let mut held = 0;
        self.file.seek(SeekFrom::Start(self.read)).map_err(failed)?;
        loop {
            let got = self.file.read(&mut piece[held..]).map_err(failed)?;
            held += got;
            let end = piece[..held].iter().rposition(|b| *b == b'\n');
            if let Some(end) = end {
                self.take(&piece[..=end]);
                return Ok(true);
            }
            if got == 0 {
                // A line still being written waits for its end.
                return Ok(false);
            }
            if held == piece.len() {
                piece.resize(held * 2, 0);
            }
        }
    }

    fn take(&mut self, piece: &[u8]) {
        let mut at = 0;
        for line in piece.split_inclusive(|b| *b == b'\n') {
            if self.levels.len().is_multiple_of(EVERY) && !self.levels.is_empty() {
                self.starts.push(self.read + at as u64);
            }
            let above = self.levels.last().map_or(0, |level| level & !OWN);
            self.levels.push(match level_of(line) {
                Some(level) => level as u8 | OWN,
                None => above,
            });
            at += line.len();
        }
        self.read += piece.len() as u64;
    }

    /// Shows only what `filter` lets through; [`Self::look`] finds it.
    pub fn filter(&mut self, filter: Option<Filter>) {
        self.matches = filter.map(|filter| Matches {
            filter,
            lines: Vec::new(),
            seen: 0,
            showing: false,
        });
    }

    /// Looks on for what the filter shows, a piece at most; whether there was more to look at.
    pub fn look(&mut self) -> Result<bool> {
        let Some(mut matches) = self.matches.take() else {
            return Ok(false);
        };
        let from = matches.seen;
        if from == self.levels.len() {
            self.matches = Some(matches);
            return Ok(false);
        }
        // By the level alone nothing needs to be read.
        let count = if matches.filter.text.is_some() {
            4096
        } else {
            1 << 20
        };
        let to = (from + count).min(self.levels.len());
        let texts = match &matches.filter.text {
            Some(_) => self.texts(from, to - from),
            None => Ok(Vec::new()),
        };
        let texts = match texts {
            Ok(texts) => texts,
            Err(error) => {
                self.matches = Some(matches);
                return Err(error);
            }
        };
        for line in from..to {
            let level = self.levels[line];
            let own = level & OWN != 0;
            let enough = Level::from_number(level & !OWN) >= matches.filter.least;
            let found = enough
                && match &matches.filter.text {
                    Some(text) => {
                        text.is_match(&shown(&texts[line - from].0)) || (!own && matches.showing)
                    }
                    None => true,
                };
            // What follows a line shown belongs to it, as its stack trace does.
            if own || found {
                matches.showing = found;
            }
            if found {
                matches.lines.push(u32::try_from(line).unwrap_or(u32::MAX));
            }
        }
        matches.seen = to;
        self.matches = Some(matches);
        Ok(true)
    }

    /// The beginnings of `count` lines from `from`, and whether each was cut.
    fn texts(&mut self, from: usize, count: usize) -> Result<Vec<(Vec<u8>, bool)>> {
        let path = self.path.clone();
        let failed = |e: std::io::Error| io(&path, &e);
        let mut found = Vec::with_capacity(count);
        if count == 0 {
            return Ok(found);
        }
        let first = from / EVERY;
        let mut skip = from - first * EVERY;
        self.file
            .seek(SeekFrom::Start(self.starts[first]))
            .map_err(failed)?;
        let mut left = self.read - self.starts[first];
        let mut piece = vec![0; PIECE.min(256 * 1024)];
        let (mut line, mut cut) = (Vec::new(), false);
        while left > 0 && found.len() < count {
            let most = piece.len().min(usize::try_from(left).unwrap_or(usize::MAX));
            let got = self.file.read(&mut piece[..most]).map_err(failed)?;
            if got == 0 {
                break;
            }
            left -= got as u64;
            for part in piece[..got].split_inclusive(|b| *b == b'\n') {
                let ended = part.ends_with(b"\n");
                if skip == 0 {
                    let text = part.strip_suffix(b"\n").unwrap_or(part);
                    let room = LONGEST.saturating_sub(line.len());
                    line.extend_from_slice(&text[..text.len().min(room)]);
                    cut |= text.len() > room;
                }
                if !ended {
                    continue;
                }
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                found.push((std::mem::take(&mut line), std::mem::take(&mut cut)));
                if found.len() == count {
                    break;
                }
            }
        }
        // The file got shorter since: what is gone is shown empty until it is read again.
        found.resize(count, (Vec::new(), false));
        Ok(found)
    }

    fn line(&self, line: usize, (text, cut): &(Vec<u8>, bool)) -> Line {
        Line {
            line,
            level: Level::from_number(self.levels[line] & !OWN),
            text: shown(text),
            cut: *cut,
        }
    }

    /// `count` of the lines shown, from the `from`th of them.
    pub fn rows(&mut self, from: usize, count: usize) -> Result<Vec<Line>> {
        let to = (from + count).min(self.shown());
        if from >= to {
            return Ok(Vec::new());
        }
        let wanted: Vec<usize> = match &self.matches {
            None => (from..to).collect(),
            Some(m) => m.lines[from..to].iter().map(|l| *l as usize).collect(),
        };
        let mut rows = Vec::with_capacity(wanted.len());
        // Lines that stand together are read together.
        for run in wanted.chunk_by(|a, b| a + 1 == *b) {
            let texts = self.texts(run[0], run.len())?;
            rows.extend(
                run.iter()
                    .zip(&texts)
                    .map(|(line, text)| self.line(*line, text)),
            );
        }
        Ok(rows)
    }

    /// Where line `line` of the file is among those shown, or the next one that is.
    pub fn place_of(&self, line: usize) -> usize {
        match &self.matches {
            None => line.min(self.levels.len()),
            Some(m) => m.lines.partition_point(|l| (*l as usize) < line),
        }
    }
}

#[cfg(unix)]
fn same_file(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    (a.dev(), a.ino()) == (b.dev(), b.ino())
}

/// Windows keeps a file that is open from being replaced; its time of creation tells the rest.
#[cfg(not(unix))]
fn same_file(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    a.created().ok() == b.created().ok()
}

const _: () = assert!(HEAD < LONGEST);

#[cfg(test)]
#[path = "log_test.rs"]
mod tests;
