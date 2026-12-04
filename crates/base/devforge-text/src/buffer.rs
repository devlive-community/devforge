//! The document text buffer: a rope with validated byte-range edits.

use devforge_base::{Error, Result};
use ropey::Rope;
use serde::{Deserialize, Serialize};

use crate::range::{TextRange, TextSize};

/// Replace the text in `range` with `insert`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEdit {
    pub range: TextRange,
    pub insert: String,
}

impl TextEdit {
    pub fn replace(range: TextRange, insert: impl Into<String>) -> Self {
        Self {
            range,
            insert: insert.into(),
        }
    }

    pub fn insert(offset: TextSize, text: impl Into<String>) -> Self {
        Self::replace(TextRange::empty(offset), text)
    }

    pub fn delete(range: TextRange) -> Self {
        Self::replace(range, String::new())
    }
}

/// Text of an open document. Cheap to clone (structural sharing).
#[derive(Debug, Clone, Default)]
pub struct TextBuffer {
    rope: Rope,
}

impl TextBuffer {
    pub fn new(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
        }
    }

    pub fn len(&self) -> TextSize {
        TextSize::new(u32::try_from(self.rope.len_bytes()).expect("text longer than 4 GiB"))
    }

    pub fn is_empty(&self) -> bool {
        self.rope.len_bytes() == 0
    }

    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn slice(&self, range: TextRange) -> Result<String> {
        let (start, end) = self.char_range(range)?;
        Ok(self.rope.slice(start..end).to_string())
    }

    /// Applies one edit.
    pub fn apply(&mut self, edit: &TextEdit) -> Result<()> {
        self.apply_all(std::slice::from_ref(edit))
    }

    /// Applies non-overlapping edits given in any order, with ranges relative to the text
    /// before any of them. Either every edit is applied or none.
    pub fn apply_all(&mut self, edits: &[TextEdit]) -> Result<()> {
        let mut ordered: Vec<&TextEdit> = edits.iter().collect();
        ordered.sort_by_key(|edit| (edit.range.start(), edit.range.end()));
        for pair in ordered.windows(2) {
            if pair[0].range.end() > pair[1].range.start() {
                return Err(Error::new("text.edits.overlapping")
                    .with("first", format!("{:?}", pair[0].range))
                    .with("second", format!("{:?}", pair[1].range)));
            }
        }
        let resolved = ordered
            .iter()
            .map(|edit| Ok((self.char_range(edit.range)?, edit.insert.as_str())))
            .collect::<Result<Vec<_>>>()?;
        for ((start, end), insert) in resolved.into_iter().rev() {
            self.rope.remove(start..end);
            self.rope.insert(start, insert);
        }
        Ok(())
    }

    /// Converts a byte range to a char range, checking bounds and character boundaries.
    fn char_range(&self, range: TextRange) -> Result<(usize, usize)> {
        if range.end() > self.len() {
            return Err(Error::new("text.range.out-of-bounds")
                .with("range", format!("{range:?}"))
                .with("len", self.len().raw()));
        }
        let start = self.char_at(range.start(), range)?;
        let end = self.char_at(range.end(), range)?;
        Ok((start, end))
    }

    fn char_at(&self, offset: TextSize, range: TextRange) -> Result<usize> {
        let byte = offset.to_usize();
        let char_index = self.rope.byte_to_char(byte);
        if self.rope.char_to_byte(char_index) == byte {
            Ok(char_index)
        } else {
            Err(Error::new("text.range.not-char-boundary")
                .with("range", format!("{range:?}"))
                .with("offset", offset.raw()))
        }
    }
}

impl std::fmt::Display for TextBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for chunk in self.rope.chunks() {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "buffer_test.rs"]
mod tests;
