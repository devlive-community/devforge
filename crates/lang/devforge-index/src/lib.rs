//! Code index storage. An index is kept as immutable segments: files that map keys to the
//! files of the project holding them, each with a value of the index's own.
//!
//! A segment file (`*.seg`), all integers little-endian, `varint` an unsigned LEB128:
//!
//! - the magic `DFIDXSEG` and the format version (`u32`);
//! - the header: the index id (`varint` length and UTF-8), the index version (`varint`) and
//!   the platform version that wrote it (`varint` length and UTF-8);
//! - the files the segment covers, a `varint` length and a serialized roaring bitmap: a file
//!   is covered when the segment holds everything the index knows of it, keys or none;
//! - the keys, a `varint` length and an FST map from each key to the offset of its postings;
//! - the postings, a `varint` length and the posting lists one after another (see
//!   [`postings`]).
//!
//! A segment is read from a memory map, its keys straight from the mapped bytes; a key's
//! posting list is decoded when it is asked for. Reading checks every length and offset, so a
//! cut or foreign file is refused with an error; bytes changed inside the key map are only
//! caught once segments carry checksums.

mod postings;
mod segment;
mod varint;

pub use postings::Postings;
pub use segment::{FORMAT_VERSION, MAGIC, Segment, SegmentHeader, SegmentWriter};
