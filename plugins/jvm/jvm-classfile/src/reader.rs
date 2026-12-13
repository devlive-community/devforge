//! A cursor over the bytes of a class file, failing instead of reading past the end.

use devforge_base::{Error, Result};

/// The error of a class file that does not read: cut short or holding what cannot be.
pub fn malformed(reason: &'static str) -> Error {
    Error::new("classfile.malformed").with("reason", reason)
}

#[derive(Debug, Clone)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.at >= self.bytes.len()
    }

    pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(len)
            .filter(|end| *end <= self.bytes.len())
            .ok_or_else(|| malformed("truncated"))?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    pub fn u1(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u2(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn u4(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A length of `u4`, which must fit in what is left.
    pub fn len4(&mut self) -> Result<usize> {
        let len = usize::try_from(self.u4()?).map_err(|_| malformed("length"))?;
        if len > self.bytes.len() - self.at {
            return Err(malformed("truncated"));
        }
        Ok(len)
    }
}
