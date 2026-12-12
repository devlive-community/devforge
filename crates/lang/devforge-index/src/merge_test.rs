use std::ops::ControlFlow;

use devforge_base::FileId;
use roaring::RoaringBitmap;

use super::{merge, merge_to};
use crate::segment::{Segment, SegmentHeader, SegmentWriter};

fn header(version: u32, platform: &str) -> SegmentHeader {
    SegmentHeader {
        index: "test.words".into(),
        index_version: version,
        platform: platform.into(),
    }
}

/// A segment of `(key, file, value)`, covering `extra` files too.
fn segment(entries: &[(&str, u32, &str)], extra: &[u32]) -> Segment {
    let mut writer = SegmentWriter::new(header(1, "0.1.0"));
    for (key, file, value) in entries {
        writer.insert(key.as_bytes(), FileId::new(*file), value.as_bytes());
    }
    for file in extra {
        writer.add_file(FileId::new(*file));
    }
    Segment::from_bytes(writer.to_bytes().expect("bytes")).expect("parses")
}

/// Every `key file=value` of `segment`, in order.
fn dump(segment: &Segment) -> Vec<String> {
    let mut out = Vec::new();
    segment
        .scan_prefix(b"", |key, postings| {
            for (file, value) in postings.iter() {
                out.push(format!(
                    "{} {}={}",
                    String::from_utf8_lossy(key),
                    file.raw(),
                    String::from_utf8_lossy(value)
                ));
            }
            ControlFlow::Continue(())
        })
        .expect("scans");
    out
}

#[test]
fn the_newest_segment_covering_a_file_has_the_last_word() {
    let old = segment(
        &[
            ("a", 1, "old"),
            ("a", 2, "two"),
            ("b", 1, "old"),
            ("c", 3, ""),
        ],
        &[],
    );
    // File 1 indexed again: it holds `a` and `d` now, no longer `b`. File 3 has no keys left.
    let new = segment(&[("a", 1, "new"), ("d", 1, "")], &[3]);
    let bytes = merge(&header(1, "0.2.0"), &[&old, &new], &RoaringBitmap::new()).expect("merges");
    let merged = Segment::from_bytes(bytes).expect("parses");
    assert_eq!(merged.header().platform, "0.2.0");
    assert_eq!(dump(&merged), ["a 1=new", "a 2=two", "d 1="]);
    assert_eq!(merged.files().iter().collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(merged.len(), 2, "keys no file holds any more are gone");
}

#[test]
fn removed_files_leave_the_merged_segment() {
    let old = segment(&[("a", 1, ""), ("a", 2, "")], &[]);
    let new = segment(&[("b", 4, "")], &[]);
    let removed: RoaringBitmap = [2, 4].into_iter().collect();
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("merged.seg");
    merge_to(&path, &header(1, "0.1.0"), &[&old, &new], &removed).expect("merges");
    let merged = Segment::open(&path).expect("opens");
    assert_eq!(dump(&merged), ["a 1="]);
    assert_eq!(merged.files().iter().collect::<Vec<_>>(), [1]);
}

#[test]
fn many_segments_merge_like_one_written_at_once() {
    let mut segments = Vec::new();
    let mut expected = std::collections::BTreeMap::new();
    for round in 0..6u32 {
        let mut entries = Vec::new();
        let files: Vec<u32> = (0..50).filter(|f| (f + round) % 3 == 0).collect();
        for &file in &files {
            for key in expected.values_mut() {
                let map: &mut std::collections::BTreeMap<u32, String> = key;
                map.remove(&file);
            }
            for k in 0..4 {
                let key = format!("k{}", (file * 5 + k + round) % 17);
                let value = format!("{round}");
                entries.push((key.clone(), file, value.clone()));
                expected
                    .entry(key)
                    .or_insert_with(std::collections::BTreeMap::new)
                    .insert(file, value);
            }
        }
        let borrowed: Vec<(&str, u32, &str)> = entries
            .iter()
            .map(|(k, f, v)| (k.as_str(), *f, v.as_str()))
            .collect();
        segments.push(segment(&borrowed, &files));
    }
    let refs: Vec<&Segment> = segments.iter().collect();
    let merged = Segment::from_bytes(
        merge(&header(1, "0.1.0"), &refs, &RoaringBitmap::new()).expect("merges"),
    )
    .expect("parses");
    let want: Vec<String> = expected
        .iter()
        .flat_map(|(key, files)| {
            files
                .iter()
                .map(move |(file, value)| format!("{key} {file}={value}"))
        })
        .collect();
    assert_eq!(dump(&merged), want);
}

#[test]
fn segments_of_another_index_or_version_do_not_merge() {
    let one = segment(&[("a", 1, "")], &[]);
    let error = merge(&header(2, "0.1.0"), &[&one], &RoaringBitmap::new()).expect_err("version");
    assert_eq!(error.code(), "index.segment.mismatch");
}
