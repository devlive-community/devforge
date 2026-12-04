//! Conversions between byte offsets, line/column pairs and UTF-16 columns.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::range::{TextRange, TextSize};

/// Zero-based line and UTF-8 byte column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LineCol {
    pub line: u32,
    pub col: u32,
}

/// Zero-based line and UTF-16 code unit column, as used by the frontend editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Utf16LineCol {
    pub line: u32,
    pub col: u32,
}

/// A non-ASCII character inside a line, by its UTF-8 column range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WideChar {
    start: u32,
    end: u32,
}

impl WideChar {
    fn utf8_len(self) -> u32 {
        self.end - self.start
    }

    /// Characters outside the basic multilingual plane need a surrogate pair.
    fn utf16_len(self) -> u32 {
        if self.utf8_len() == 4 { 2 } else { 1 }
    }
}

/// Line starts of a text plus the non-ASCII characters needed for UTF-16 conversion.
///
/// Lines end at `\n`; a preceding `\r` belongs to the line content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndex {
    len: TextSize,
    line_starts: Vec<TextSize>,
    wide_chars: HashMap<u32, Vec<WideChar>>,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut line_starts = vec![TextSize::ZERO];
        let mut wide_chars: HashMap<u32, Vec<WideChar>> = HashMap::new();
        let mut line = 0_u32;
        let mut line_start = 0_usize;
        for (offset, c) in text.char_indices() {
            if c == '\n' {
                line += 1;
                line_start = offset + 1;
                line_starts.push(TextSize::of(&text[..line_start]));
            } else if !c.is_ascii() {
                let start = to_u32(offset - line_start);
                let end = start + to_u32(c.len_utf8());
                wide_chars
                    .entry(line)
                    .or_default()
                    .push(WideChar { start, end });
            }
        }
        Self {
            len: TextSize::of(text),
            line_starts,
            wide_chars,
        }
    }

    pub fn len(&self) -> TextSize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == TextSize::ZERO
    }

    pub fn line_count(&self) -> u32 {
        to_u32(self.line_starts.len())
    }

    /// The byte range of `line`, including its trailing `\n`.
    pub fn line_range(&self, line: u32) -> Option<TextRange> {
        let start = *self.line_starts.get(line as usize)?;
        let end = self
            .line_starts
            .get(line as usize + 1)
            .copied()
            .unwrap_or(self.len);
        Some(TextRange::new(start, end))
    }

    /// Line and byte column of `offset`; `None` when it lies past the end of the text.
    pub fn line_col(&self, offset: TextSize) -> Option<LineCol> {
        if offset > self.len {
            return None;
        }
        let line = self.line_starts.partition_point(|start| *start <= offset) - 1;
        Some(LineCol {
            line: to_u32(line),
            col: (offset - self.line_starts[line]).raw(),
        })
    }

    /// Byte offset of `position`; `None` when outside the line or inside a character.
    pub fn offset(&self, position: LineCol) -> Option<TextSize> {
        let range = self.line_range(position.line)?;
        if position.col > range.len().raw() {
            return None;
        }
        let splits_char = self
            .line_wide_chars(position.line)
            .iter()
            .any(|c| c.start < position.col && position.col < c.end);
        (!splits_char).then(|| range.start() + TextSize::new(position.col))
    }

    pub fn to_utf16(&self, position: LineCol) -> Utf16LineCol {
        let shrink: u32 = self
            .line_wide_chars(position.line)
            .iter()
            .take_while(|c| c.end <= position.col)
            .map(|c| c.utf8_len() - c.utf16_len())
            .sum();
        Utf16LineCol {
            line: position.line,
            col: position.col - shrink,
        }
    }

    /// `None` when the column points between the two halves of a surrogate pair.
    pub fn to_utf8(&self, position: Utf16LineCol) -> Option<LineCol> {
        let mut col = position.col;
        let mut delta = 0;
        for c in self.line_wide_chars(position.line) {
            let start16 = c.start - delta;
            if position.col <= start16 {
                break;
            }
            if position.col < start16 + c.utf16_len() {
                return None;
            }
            col += c.utf8_len() - c.utf16_len();
            delta += c.utf8_len() - c.utf16_len();
        }
        Some(LineCol {
            line: position.line,
            col,
        })
    }

    fn line_wide_chars(&self, line: u32) -> &[WideChar] {
        self.wide_chars.get(&line).map_or(&[], Vec::as_slice)
    }
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).expect("text longer than 4 GiB")
}

#[cfg(test)]
#[path = "line_index_test.rs"]
mod tests;
