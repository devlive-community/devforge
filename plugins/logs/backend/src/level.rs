//! The level a line of a log says it has, whatever program wrote it: `INFO` as a word of its
//! own (Logback, Log4j, Spring), `[error]` (nginx), `level=warn` and `"level":"warn"`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum Level {
    /// Lines before the first with a level.
    None,
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn from_number(number: u8) -> Self {
        match number {
            1 => Self::Trace,
            2 => Self::Debug,
            3 => Self::Info,
            4 => Self::Warn,
            5 => Self::Error,
            _ => Self::None,
        }
    }
}

/// How much of a line is looked at: levels stand near its beginning.
pub const HEAD: usize = 400;

fn named(word: &[u8]) -> Option<Level> {
    let is = |name: &str| word.eq_ignore_ascii_case(name.as_bytes());
    if !(4..=9).contains(&word.len()) {
        return None;
    }
    if is("info") || is("notice") {
        Some(Level::Info)
    } else if is("warn") || is("warning") {
        Some(Level::Warn)
    } else if is("error") || is("fatal") || is("severe") || is("critical") {
        Some(Level::Error)
    } else if is("debug") || is("fine") {
        Some(Level::Debug)
    } else if is("trace") || is("finer") || is("finest") {
        Some(Level::Trace)
    } else {
        None
    }
}

/// The level `line` says; `None` for one that goes on with what is above it, as the lines of a
/// stack trace do.
pub fn level_of(line: &[u8]) -> Option<Level> {
    let line = &line[..line.len().min(HEAD)];
    if line.first().is_none_or(u8::is_ascii_whitespace) {
        return None;
    }
    let mut at = 0;
    while at < line.len() {
        // Colors a terminal would show: `ESC [ 32 m`.
        if line[at] == 0x1b {
            at += 1;
            while at < line.len() && !line[at].is_ascii_alphabetic() {
                at += 1;
            }
            at += 1;
            continue;
        }
        if !line[at].is_ascii_alphanumeric() && line[at] != b'_' {
            at += 1;
            continue;
        }
        let start = at;
        while at < line.len() && (line[at].is_ascii_alphanumeric() || line[at] == b'_') {
            at += 1;
        }
        let word = &line[start..at];
        let Some(level) = named(word) else { continue };
        let before = &line[..start];
        // In capitals it is a level, else only where one is expected: "an error" is none.
        let marked = before.ends_with(b"[")
            || before.ends_with(b"level=")
            || before.ends_with(b"level\":\"")
            || before.ends_with(b"level\": \"");
        if marked || word.iter().all(u8::is_ascii_uppercase) {
            return Some(level);
        }
    }
    None
}

#[cfg(test)]
#[path = "level_test.rs"]
mod tests;
