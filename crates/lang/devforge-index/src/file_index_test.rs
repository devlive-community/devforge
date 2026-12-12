use std::ops::ControlFlow;

use devforge_base::FileId;

use super::{Entries, FileIndex, MANIFEST, Options};
use crate::segment::SegmentHeader;

fn header(version: u32) -> SegmentHeader {
    SegmentHeader {
        index: "words".into(),
        index_version: version,
        platform: "0.1.0".into(),
    }
}

fn entries(pairs: &[(&str, &str)]) -> Entries {
    pairs
        .iter()
        .map(|(k, v)| (k.as_bytes().to_vec(), v.as_bytes().to_vec()))
        .collect()
}

fn files_of(index: &FileIndex, key: &str) -> Vec<(u32, String)> {
    index
        .get(key.as_bytes())
        .expect("reads")
        .into_iter()
        .map(|(f, v)| (f.raw(), String::from_utf8_lossy(&v).into_owned()))
        .collect()
}

fn small() -> Options {
    Options {
        flush_files: 2,
        max_segments: 3,
        ..Options::default()
    }
}

#[test]
fn a_new_index_needs_a_full_build_and_answers_from_memory() {
    let dir = tempfile::tempdir().expect("temp");
    let mut index = FileIndex::open(dir.path(), header(1), Options::default()).expect("opens");
    assert!(index.needs_full_build());
    index
        .update(FileId::new(1), entries(&[("a", "1"), ("b", "")]))
        .expect("updates");
    index
        .update(FileId::new(2), entries(&[("a", "2")]))
        .expect("updates");
    assert_eq!(index.segment_count(), 0);
    assert_eq!(
        files_of(&index, "a"),
        [(1, "1".to_string()), (2, "2".to_string())]
    );
    index
        .update(FileId::new(1), entries(&[("c", "")]))
        .expect("updates");
    assert_eq!(files_of(&index, "a"), [(2, "2".to_string())]);
    assert!(files_of(&index, "b").is_empty());
}

#[test]
fn what_was_flushed_is_there_after_opening_again() {
    let dir = tempfile::tempdir().expect("temp");
    {
        let mut index = FileIndex::open(dir.path(), header(1), small()).expect("opens");
        index
            .update(FileId::new(1), entries(&[("a", "x")]))
            .expect("updates");
        index
            .update(FileId::new(2), entries(&[("a", "y")]))
            .expect("flushes at two files");
        assert_eq!(index.segment_count(), 1);
        index
            .update(FileId::new(3), entries(&[("a", "z")]))
            .expect("updates");
        index.flush().expect("flushes");
    }
    let index = FileIndex::open(dir.path(), header(1), small()).expect("opens");
    assert!(!index.needs_full_build());
    assert_eq!(index.segment_count(), 2);
    assert_eq!(files_of(&index, "a").len(), 3);
    assert_eq!(index.files().iter().collect::<Vec<_>>(), [1, 2, 3]);
}

#[test]
fn newer_segments_hide_older_ones_and_removed_files_go() {
    let dir = tempfile::tempdir().expect("temp");
    let mut index = FileIndex::open(dir.path(), header(1), small()).expect("opens");
    index
        .update(FileId::new(1), entries(&[("a", "old")]))
        .expect("updates");
    index
        .update(FileId::new(2), entries(&[("a", "two")]))
        .expect("updates");
    index
        .update(FileId::new(1), entries(&[("b", "new")]))
        .expect("updates");
    index.remove(FileId::new(2)).expect("removes");
    assert_eq!(index.segment_count(), 2);
    assert!(files_of(&index, "a").is_empty());
    assert_eq!(files_of(&index, "b"), [(1, "new".to_string())]);
    assert_eq!(index.files().iter().collect::<Vec<_>>(), [1]);

    index.compact().expect("compacts");
    assert_eq!(index.segment_count(), 1);
    assert_eq!(files_of(&index, "b"), [(1, "new".to_string())]);
    assert_eq!(index.files().iter().collect::<Vec<_>>(), [1]);
    let names: Vec<String> = std::fs::read_dir(dir.path())
        .expect("lists")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names.len(),
        3,
        "the manifest, the content cache and one segment: {names:?}"
    );
}

#[test]
fn too_many_segments_merge_by_themselves() {
    let dir = tempfile::tempdir().expect("temp");
    let options = Options {
        flush_files: 1,
        max_segments: 3,
        ..Options::default()
    };
    let mut index = FileIndex::open(dir.path(), header(1), options).expect("opens");
    for file in 0..10 {
        index
            .update(FileId::new(file), entries(&[("k", &file.to_string())]))
            .expect("updates");
        assert!(index.segment_count() <= 3);
    }
    assert_eq!(files_of(&index, "k").len(), 10);
}

#[test]
fn prefixes_scan_across_memory_and_segments() {
    let dir = tempfile::tempdir().expect("temp");
    let mut index = FileIndex::open(dir.path(), header(1), small()).expect("opens");
    index
        .update(FileId::new(1), entries(&[("ab", ""), ("b", "")]))
        .expect("updates");
    index
        .update(FileId::new(2), entries(&[("ac", "")]))
        .expect("flushes");
    index
        .update(FileId::new(1), entries(&[("ad", "")]))
        .expect("in memory");
    let mut keys = Vec::new();
    index
        .scan_prefix(b"a", |key, files| {
            keys.push((String::from_utf8_lossy(key).into_owned(), files.len()));
            ControlFlow::Continue(())
        })
        .expect("scans");
    assert_eq!(keys, [("ac".to_string(), 1), ("ad".to_string(), 1)]);
}

#[test]
fn a_broken_or_outdated_store_starts_over() {
    let dir = tempfile::tempdir().expect("temp");
    {
        let mut index = FileIndex::open(dir.path(), header(1), small()).expect("opens");
        index
            .update(FileId::new(1), entries(&[("a", "")]))
            .expect("updates");
        index.flush().expect("flushes");
    }
    std::fs::write(dir.path().join("77.seg.partial"), b"cut").expect("write");
    let index = FileIndex::open(dir.path(), header(1), small()).expect("opens");
    assert!(!index.needs_full_build());
    assert!(!dir.path().join("77.seg.partial").exists(), "left-overs go");
    drop(index);

    let mut index = FileIndex::open(dir.path(), header(1), small()).expect("opens");
    index.remember(crate::hash(b"x"), &entries(&[("a", "")]));
    index.flush().expect("flushes");
    drop(index);
    let index = FileIndex::open(dir.path(), header(2), small()).expect("opens");
    assert!(index.needs_full_build(), "another index version");
    assert!(
        index.cached(&crate::hash(b"x")).expect("reads").is_none(),
        "what another version found is gone"
    );
    assert!(files_of(&index, "a").is_empty());
    drop(index);

    let mut index = FileIndex::open(dir.path(), header(2), small()).expect("opens");
    assert!(!index.needs_full_build());
    index
        .update(FileId::new(1), entries(&[("a", "")]))
        .expect("updates");
    index.flush().expect("flushes");
    drop(index);
    let segment = std::fs::read_dir(dir.path())
        .expect("lists")
        .flatten()
        .find(|e| e.file_name().to_string_lossy().ends_with(".seg"))
        .expect("a segment");
    let mut bytes = std::fs::read(segment.path()).expect("read");
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(segment.path(), bytes).expect("write");
    let index = FileIndex::open(dir.path(), header(2), small()).expect("opens");
    assert!(index.needs_full_build(), "a segment fails its checksum");
    assert_eq!(index.segment_count(), 0);

    std::fs::write(dir.path().join(MANIFEST), b"nonsense").expect("write");
    let index = FileIndex::open(dir.path(), header(2), small()).expect("opens");
    assert!(index.needs_full_build());
}
