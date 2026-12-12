use std::ops::ControlFlow;

use devforge_base::FileId;

use super::{FORMAT_VERSION, MAGIC, Segment, SegmentHeader, SegmentWriter, after_prefix};

fn header() -> SegmentHeader {
    SegmentHeader {
        index: "test.words".into(),
        index_version: 3,
        platform: "0.1.0".into(),
    }
}

fn file(raw: u32) -> FileId {
    FileId::new(raw)
}

fn sample() -> SegmentWriter {
    let mut writer = SegmentWriter::new(header());
    writer.insert(b"beta", file(2), b"");
    writer.insert(b"alpha", file(1), b"line 1");
    writer.insert(b"alpha", file(4), b"line 9");
    writer.insert(b"alpha", file(1), b"line 2");
    writer.insert(b"alphabet", file(4), b"");
    writer.add_file(file(7));
    writer
}

fn keys_of(segment: &Segment, prefix: &[u8]) -> Vec<String> {
    let mut keys = Vec::new();
    segment
        .scan_prefix(prefix, |key, _| {
            keys.push(String::from_utf8_lossy(key).into_owned());
            ControlFlow::Continue(())
        })
        .expect("scans");
    keys
}

#[test]
fn a_written_segment_reads_back() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("a.seg");
    sample().write(&path).expect("writes");
    assert!(!dir.path().join("a.seg.partial").exists());

    let segment = Segment::open(&path).expect("opens");
    assert_eq!(segment.header(), &header());
    assert_eq!(segment.len(), 3);
    assert_eq!(segment.files().iter().collect::<Vec<_>>(), [1, 2, 4, 7]);

    let alpha = segment.get(b"alpha").expect("reads").expect("present");
    assert_eq!(
        alpha.value(file(1)),
        Some(&b"line 2"[..]),
        "the later value"
    );
    assert_eq!(alpha.value(file(4)), Some(&b"line 9"[..]));
    assert_eq!(alpha.len(), 2);
    assert!(segment.get(b"gamma").expect("reads").is_none());
    assert!(segment.get(b"alp").expect("reads").is_none());
}

#[test]
fn keys_scan_by_prefix_and_range_in_order() {
    let segment = Segment::from_bytes(sample().to_bytes().expect("bytes")).expect("parses");
    assert_eq!(keys_of(&segment, b"alpha"), ["alpha", "alphabet"]);
    assert_eq!(keys_of(&segment, b""), ["alpha", "alphabet", "beta"]);
    assert!(keys_of(&segment, b"z").is_empty());

    let mut seen = Vec::new();
    segment
        .scan_range(b"alphabet", Some(b"c"), |key, postings| {
            seen.push((key.to_vec(), postings.len()));
            ControlFlow::Continue(())
        })
        .expect("scans");
    assert_eq!(seen, [(b"alphabet".to_vec(), 1), (b"beta".to_vec(), 1)]);

    let mut first = Vec::new();
    segment
        .scan_range(b"", None, |key, _| {
            first.push(key.to_vec());
            ControlFlow::Break(())
        })
        .expect("scans");
    assert_eq!(first, [b"alpha".to_vec()]);
}

#[test]
fn an_empty_segment_still_names_its_files() {
    let mut writer = SegmentWriter::new(header());
    writer.add_file(file(5));
    assert!(writer.is_empty());
    let segment = Segment::from_bytes(writer.to_bytes().expect("bytes")).expect("parses");
    assert!(segment.is_empty());
    assert!(segment.files().contains(5));
}

#[test]
fn foreign_or_broken_files_are_refused() {
    let bytes = sample().to_bytes().expect("bytes");
    assert_eq!(&bytes[..8], MAGIC);

    let mut other = bytes.clone();
    other[8..12].copy_from_slice(&(FORMAT_VERSION + 1).to_le_bytes());
    let error = Segment::from_bytes(other).expect_err("newer format");
    assert_eq!(error.code(), "index.segment.format");

    let mut magic = bytes.clone();
    magic[0] = b'X';
    assert_eq!(
        Segment::from_bytes(magic).expect_err("magic").code(),
        "index.segment.corrupt"
    );
    // Every cut of the file is refused, none panics.
    for len in 0..bytes.len() {
        assert!(Segment::from_bytes(bytes[..len].to_vec()).is_err(), "{len}");
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(Segment::from_bytes(longer).is_err());
    // Any byte changed after the magic and version is caught by the checksum.
    for at in 12..bytes.len() {
        let mut changed = bytes.clone();
        changed[at] ^= 0x10;
        let error = Segment::from_bytes(changed).expect_err("changed");
        assert_eq!(error.code(), "index.segment.checksum", "{at}");
    }

    let dir = tempfile::tempdir().expect("temp");
    let empty = dir.path().join("empty.seg");
    std::fs::write(&empty, b"").expect("write");
    assert!(Segment::open(&empty).is_err());
    let error = Segment::open(&dir.path().join("none.seg")).expect_err("missing");
    assert_eq!(error.code(), "index.segment.io");
}

#[test]
fn many_keys_and_files_round_trip() {
    let mut writer = SegmentWriter::new(header());
    for f in 0..2000u32 {
        for k in 0..5u32 {
            let key = format!("key{:04}", (f * 7 + k * 13) % 1500);
            writer.insert(key.as_bytes(), file(f), &f.to_le_bytes());
        }
    }
    let segment = Segment::from_bytes(writer.to_bytes().expect("bytes")).expect("parses");
    assert_eq!(segment.len(), writer.len());
    let mut total = 0;
    segment
        .scan_prefix(b"key", |key, postings| {
            for (f, value) in postings.iter() {
                assert_eq!(value, f.raw().to_le_bytes(), "{key:?}");
                total += 1;
            }
            ControlFlow::Continue(())
        })
        .expect("scans");
    assert_eq!(total, 10_000);
}

#[test]
fn a_prefix_ends_before_the_next_byte() {
    assert_eq!(after_prefix(b"ab"), Some(b"ac".to_vec()));
    assert_eq!(after_prefix(&[b'a', 0xff]), Some(b"b".to_vec()));
    assert_eq!(after_prefix(&[0xff, 0xff]), None);
    assert_eq!(after_prefix(b""), None);

    let mut writer = SegmentWriter::new(header());
    for key in [&[1u8, 0xff][..], &[1, 0xff, 0], &[2], &[0xff]] {
        writer.insert(key, file(1), b"");
    }
    let segment = Segment::from_bytes(writer.to_bytes().expect("bytes")).expect("parses");
    let mut seen = Vec::new();
    segment
        .scan_prefix(&[1, 0xff], |key, _| {
            seen.push(key.to_vec());
            ControlFlow::Continue(())
        })
        .expect("scans");
    assert_eq!(seen, [vec![1, 0xff], vec![1, 0xff, 0]]);
}
