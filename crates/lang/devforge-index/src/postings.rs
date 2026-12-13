//! Posting lists: the files that hold a key, with a value for each.
//!
//! Encoded as a flags byte, the files, then the values when there are any:
//!
//! - flags bit 0: the files are a serialized roaring bitmap (a `varint` length and the
//!   bitmap) rather than a `varint` count and the ascending ids as `varint` differences, the
//!   first from zero. The writer takes whichever is smaller;
//! - flags bit 1: a value follows for each file in ascending order, each a `varint` length and
//!   its bytes. Without it every value is empty.

use devforge_base::{FileId, Result};
use roaring::RoaringBitmap;

use crate::varint::{self, Reader, corrupt};

const ROARING: u8 = 1;
const VALUES: u8 = 2;

/// The files that hold a key and the value of the key in each.
#[derive(Debug, Clone, PartialEq)]
pub struct Postings {
    files: RoaringBitmap,
    /// A value for each file in ascending order; empty when every value is empty.
    values: Vec<Vec<u8>>,
}

impl Postings {
    /// The files, ascending.
    pub fn files(&self) -> &RoaringBitmap {
        &self.files
    }

    pub fn len(&self) -> usize {
        self.files.len() as usize
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn contains(&self, file: FileId) -> bool {
        self.files.contains(file.raw())
    }

    /// The value in `file`, if it holds the key.
    pub fn value(&self, file: FileId) -> Option<&[u8]> {
        if !self.files.contains(file.raw()) {
            return None;
        }
        if self.values.is_empty() {
            return Some(&[]);
        }
        let at = usize::try_from(self.files.rank(file.raw()) - 1).ok()?;
        self.values.get(at).map(Vec::as_slice)
    }

    /// Each file with its value, ascending.
    pub fn iter(&self) -> impl Iterator<Item = (FileId, &[u8])> + '_ {
        self.files.iter().enumerate().map(|(at, file)| {
            let value = self.values.get(at).map_or(&[][..], Vec::as_slice);
            (FileId::new(file), value)
        })
    }
}

/// Appends the posting list of `entries` (ascending by file) to `out`.
pub fn encode<'a>(out: &mut Vec<u8>, entries: impl Iterator<Item = (u32, &'a [u8])> + Clone) {
    let files: RoaringBitmap = entries.clone().map(|(file, _)| file).collect();
    let mut deltas = Vec::new();
    varint::put(&mut deltas, files.len());
    let mut last = 0;
    for file in &files {
        varint::put(&mut deltas, u64::from(file - last));
        last = file;
    }
    let roaring_size = files.serialized_size();
    let use_roaring = roaring_size + varint::size(roaring_size as u64) < deltas.len();
    let has_values = entries.clone().any(|(_, value)| !value.is_empty());
    out.push((u8::from(use_roaring) * ROARING) | (u8::from(has_values) * VALUES));
    if use_roaring {
        let mut bitmap = Vec::with_capacity(roaring_size);
        // Writing to a vector does not fail.
        let _ = files.serialize_into(&mut bitmap);
        varint::put_bytes(out, &bitmap);
    } else {
        out.extend_from_slice(&deltas);
    }
    if has_values {
        for (_, value) in entries {
            varint::put_bytes(out, value);
        }
    }
}

/// The posting list at the front of `reader`.
pub fn decode(reader: &mut Reader<'_>) -> Result<Postings> {
    let flags = reader.byte()?;
    if flags & !(ROARING | VALUES) != 0 {
        return Err(corrupt("postings-flags"));
    }
    let files = if flags & ROARING != 0 {
        let bytes = reader.bytes()?;
        RoaringBitmap::deserialize_from(bytes).map_err(|_| corrupt("postings-bitmap"))?
    } else {
        let count = reader.len()?;
        // Each id takes a byte at least: a larger count is not what was written.
        if count > reader.remaining() {
            return Err(corrupt("postings-count"));
        }
        let mut files = RoaringBitmap::new();
        let mut last = 0u32;
        for at in 0..count {
            let delta = reader.u32_varint()?;
            if at > 0 && delta == 0 {
                return Err(corrupt("postings-order"));
            }
            last = last
                .checked_add(delta)
                .ok_or_else(|| corrupt("postings-order"))?;
            files.insert(last);
        }
        files
    };
    let mut values = Vec::new();
    if flags & VALUES != 0 {
        let count = files.len() as usize;
        if count > reader.remaining() {
            return Err(corrupt("postings-values"));
        }
        values.reserve(count);
        for _ in 0..count {
            values.push(reader.bytes()?.to_vec());
        }
    }
    Ok(Postings { files, values })
}

#[cfg(test)]
#[path = "postings_test.rs"]
mod tests;
