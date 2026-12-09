//! Positions in a text: the editor's UTF-16 offsets and a language server's lines and
//! characters (UTF-16 code units, the protocol's default encoding).

use serde::{Deserialize, Serialize};

/// A position as language servers write it: a 0-based line and the UTF-16 code units before
/// it on that line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

/// A range of positions, end excluded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

/// Where each line of a text starts, in UTF-16 code units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndex {
    /// The offset each line starts at; the first is 0.
    starts: Vec<usize>,
    /// The offset each line's text ends at, before its line break.
    ends: Vec<usize>,
    /// The text's length.
    len: usize,
}

impl LineIndex {
    /// Lines end after `\n`; a `\r\n` pair ends one line. A lone `\r` also ends a line, as
    /// the protocol says.
    pub fn new(text: &str) -> Self {
        let (mut starts, mut ends) = (vec![0], Vec::new());
        let mut offset = 0;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\r' if chars.peek() == Some(&'\n') => {
                    chars.next();
                    ends.push(offset);
                    offset += 2;
                    starts.push(offset);
                }
                '\n' | '\r' => {
                    ends.push(offset);
                    offset += 1;
                    starts.push(offset);
                }
                _ => offset += c.len_utf16(),
            }
        }
        ends.push(offset);
        Self {
            starts,
            ends,
            len: offset,
        }
    }

    /// The text's length in UTF-16 code units.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    /// The position of `offset`; offsets past the end are the end.
    pub fn position(&self, offset: usize) -> Position {
        let offset = offset.min(self.len);
        let line = self.starts.partition_point(|start| *start <= offset) - 1;
        Position {
            line: u32::try_from(line).unwrap_or(u32::MAX),
            character: u32::try_from(offset - self.starts[line]).unwrap_or(u32::MAX),
        }
    }

    /// The offset of `position`. A line past the last is the end of the text; a character
    /// past its line's end is that end (before the line break), as the protocol says.
    pub fn offset(&self, position: Position) -> usize {
        let line = position.line as usize;
        let Some(start) = self.starts.get(line).copied() else {
            return self.len;
        };
        (start + position.character as usize).min(self.ends[line])
    }

    /// The offsets of `range`, start first.
    pub fn offsets(&self, range: Range) -> (usize, usize) {
        let (from, to) = (self.offset(range.start), self.offset(range.end));
        (from.min(to), from.max(to))
    }

    pub fn range(&self, from: usize, to: usize) -> Range {
        Range {
            start: self.position(from),
            end: self.position(to),
        }
    }
}

#[cfg(test)]
#[path = "lines_test.rs"]
mod tests;
