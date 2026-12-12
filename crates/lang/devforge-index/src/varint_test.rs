use super::{Reader, put, put_bytes, size};

#[test]
fn integers_round_trip_in_as_few_bytes_as_they_need() {
    for value in [0, 1, 127, 128, 300, u64::from(u32::MAX), u64::MAX] {
        let mut out = Vec::new();
        put(&mut out, value);
        assert_eq!(out.len(), size(value), "{value}");
        assert_eq!(Reader::new(&out).varint().expect("reads"), value);
    }
}

#[test]
fn a_reader_never_reads_past_the_end() {
    let mut out = Vec::new();
    put_bytes(&mut out, b"abc");
    let mut reader = Reader::new(&out[..3]);
    assert_eq!(
        reader.bytes().expect_err("short").code(),
        "index.segment.corrupt"
    );
    assert!(Reader::new(&[0x80]).varint().is_err());
    assert!(Reader::new(&[0xff; 11]).varint().is_err());
    assert!(
        Reader::new(&[0xff, 0xff, 0xff, 0xff, 0x7f])
            .u32_varint()
            .is_err()
    );
}
