use devforge_base::FileId;

use super::{decode, encode};
use crate::varint::Reader;

fn round_trip(entries: &[(u32, &[u8])]) -> (Vec<u8>, super::Postings) {
    let mut out = Vec::new();
    encode(&mut out, entries.iter().copied());
    let mut reader = Reader::new(&out);
    let postings = decode(&mut reader).expect("decodes");
    assert_eq!(reader.remaining(), 0);
    (out, postings)
}

#[test]
fn a_short_list_goes_as_differences() {
    let (bytes, postings) = round_trip(&[(3, b""), (7, b""), (300, b"")]);
    // Flags, count, then 3, 4 and 293.
    assert_eq!(bytes, [0, 3, 3, 4, 0xa5, 0x02]);
    assert_eq!(postings.files().iter().collect::<Vec<_>>(), [3, 7, 300]);
    assert_eq!(postings.value(FileId::new(7)), Some(&[][..]));
    assert_eq!(postings.value(FileId::new(8)), None);
}

#[test]
fn a_dense_list_goes_as_a_bitmap() {
    // Twenty thousand ids in a row: a byte each as differences, 8 KiB as a bitmap.
    let entries: Vec<(u32, &[u8])> = (0..20_000).map(|f| (f, &b""[..])).collect();
    let (bytes, postings) = round_trip(&entries);
    assert_eq!(bytes[0] & 1, 1, "a bitmap");
    assert!(bytes.len() < 9000);
    assert_eq!(postings.len(), 20_000);
    assert!(postings.contains(FileId::new(19_999)));
    assert!(!postings.contains(FileId::new(20_000)));
    // Every other id: a byte each as differences beats two in the bitmap's array.
    let sparse: Vec<(u32, &[u8])> = (0..5000).map(|f| (f * 2, &b""[..])).collect();
    assert_eq!(round_trip(&sparse).0[0] & 1, 0);
}

#[test]
fn values_follow_the_files() {
    let (_, postings) = round_trip(&[(0, b"a"), (5, b""), (9, b"ccc")]);
    assert_eq!(postings.value(FileId::new(0)), Some(&b"a"[..]));
    assert_eq!(postings.value(FileId::new(5)), Some(&b""[..]));
    assert_eq!(postings.value(FileId::new(9)), Some(&b"ccc"[..]));
    let all: Vec<(u32, Vec<u8>)> = postings
        .iter()
        .map(|(file, value)| (file.raw(), value.to_vec()))
        .collect();
    assert_eq!(
        all,
        [(0, b"a".to_vec()), (5, Vec::new()), (9, b"ccc".to_vec())]
    );
}

#[test]
fn broken_lists_are_errors_not_panics() {
    for bytes in [
        &[4u8][..],
        &[0, 200],
        &[0, 2, 1, 0],
        &[1, 3, 1, 2, 3],
        &[2, 1, 0, 9],
        &[
            0, 2, 0xff, 0xff, 0xff, 0xff, 0x0f, 0xff, 0xff, 0xff, 0xff, 0x0f,
        ],
    ] {
        let error = decode(&mut Reader::new(bytes)).expect_err("broken");
        assert_eq!(error.code(), "index.segment.corrupt", "{bytes:?}");
    }
}
