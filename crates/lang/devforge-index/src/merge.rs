//! Merging segments of one index into one. A newer segment's word on a file is final: of
//! every file, the merged segment keeps what the newest segment covering it holds, and
//! nothing of files removed from the project.

use std::path::Path;

use devforge_base::{Error, Result};
use fst::Streamer;
use roaring::RoaringBitmap;

use crate::segment::{Builder, Segment, SegmentHeader, write_file};

/// The bytes of the segment that holds what `segments` (oldest first) hold, under `header`,
/// without the files of `removed`. Every segment must be of the header's index and version.
pub fn merge(
    header: &SegmentHeader,
    segments: &[&Segment],
    removed: &RoaringBitmap,
) -> Result<Vec<u8>> {
    for segment in segments {
        let theirs = segment.header();
        if theirs.index != header.index || theirs.index_version != header.index_version {
            return Err(Error::new("index.segment.mismatch")
                .with("index", theirs.index.clone())
                .with("version", u64::from(theirs.index_version)));
        }
    }
    // What each segment may still say: its files that no newer segment covers.
    let mut newer = removed.clone();
    let mut kept = vec![RoaringBitmap::new(); segments.len()];
    for (at, segment) in segments.iter().enumerate().rev() {
        kept[at] = segment.files() - &newer;
        newer |= segment.files();
    }
    let files = kept
        .iter()
        .fold(RoaringBitmap::new(), |all, mine| all | mine);
    let mut builder = Builder::new(header, &files);

    let mut union = fst::map::OpBuilder::new();
    for segment in segments {
        union.push(segment.keys().stream());
    }
    let mut stream = union.union();
    while let Some((key, places)) = stream.next() {
        let mut places = places.to_vec();
        places.sort_by_key(|p| p.index);
        let mut entries: Vec<(u32, Vec<u8>)> = Vec::new();
        for place in places {
            let postings = segments[place.index].postings_at(place.value)?;
            entries.extend(
                postings
                    .iter()
                    .filter(|(file, _)| kept[place.index].contains(file.raw()))
                    .map(|(file, value)| (file.raw(), value.to_vec())),
            );
        }
        if entries.is_empty() {
            continue;
        }
        // Each file comes from one segment only, so the files are apart.
        entries.sort_unstable_by_key(|(file, _)| *file);
        builder.add(
            key,
            entries
                .iter()
                .map(|(file, value)| (*file, value.as_slice())),
        )?;
    }
    builder.finish()
}

/// Merges `segments` (oldest first) into a segment file at `path`; see [`merge`].
pub fn merge_to(
    path: &Path,
    header: &SegmentHeader,
    segments: &[&Segment],
    removed: &RoaringBitmap,
) -> Result<()> {
    write_file(path, &merge(header, segments, removed)?)
}

#[cfg(test)]
#[path = "merge_test.rs"]
mod tests;
