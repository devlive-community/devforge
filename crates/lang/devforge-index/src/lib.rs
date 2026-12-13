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
//!   [`postings`]);
//! - the CRC-32 (`u32`) of every byte before it.
//!
//! A segment is read from a memory map, its keys straight from the mapped bytes; a key's
//! posting list is decoded when it is asked for. Opening checks the checksum and reading
//! checks every length and offset, so a cut, changed or foreign file is refused with an
//! error: the index it belongs to is then built again.
//!
//! Segments of one index are merged into one with [`merge`]: of each file, the newest segment
//! covering it has the last word.
//!
//! On top of segments, [`FileIndex`] keeps one index in a directory (a manifest, its segments
//! and the files changed since, in memory), and [`FileIndexes`] runs the [`FileIndexer`]s of a
//! project over each file. [`ProjectIndex`] keeps a project's indexes up to date: the ids of
//! its files across runs, which files changed since they were indexed, and the order to index
//! them in. The [`TrigramIndexer`] is the index text searches narrow their files with, the
//! [`IdIndexer`] the one searches for the uses of a name do. A [`DeclaredIndexer`] runs an
//! index a plugin declares without code. A [`SharedIndex`] holds the indexes of a library
//! built once, read by every project that uses it.

mod content_cache;
mod declared;
mod file_index;
mod ids;
mod indexes;
mod merge;
mod paths;
mod postings;
mod project;
mod segment;
mod shared;
mod trigram;
mod varint;

pub use content_cache::{ContentHash, contribution_version, hash};
pub use declared::{
    DeclaredIndexer, Extractor, FileGlobs, JsonPath, MAX_KEY, MAX_OFFSETS, XPath, offsets,
    offsets_value,
};
pub use file_index::{Entries, FileIndex, Options};
pub use ids::{IDS, IdIndexer, IdLanguage, IdSyntax, files_with_id, place};
pub use indexes::{Computed, Computer, FileIndexer, FileIndexes, IndexInput, Indexed};
pub use merge::{merge, merge_to};
pub use postings::Postings;
pub use project::{MAX_FILE_BYTES, Priority, Progress, ProjectIndex, Stamp};
pub use segment::{FORMAT_VERSION, MAGIC, Segment, SegmentHeader, SegmentWriter};
pub use shared::{SHARED_FORMAT, SharedBuilder, SharedEntries, SharedIndex, valid_shared_key};
pub use trigram::{TRIGRAMS, TrigramIndexer, TrigramQuery, trigrams};
