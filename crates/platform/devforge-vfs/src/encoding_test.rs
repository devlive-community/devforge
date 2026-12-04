use super::{LineSeparator, TextFormat, decode_text, encode_text};

#[test]
fn round_trips_plain_utf8_with_crlf() {
    let bytes = b"class A {\r\n}\r\n";
    let decoded = decode_text(bytes, "utf-8");
    assert_eq!(decoded.text, "class A {\n}\n");
    assert_eq!(decoded.format.encoding, "UTF-8");
    assert_eq!(decoded.format.line_separator, LineSeparator::CrLf);
    assert!(!decoded.format.bom);
    assert!(!decoded.lossy);
    assert_eq!(
        encode_text(&decoded.text, &decoded.format).expect("encode"),
        bytes
    );
}

#[test]
fn keeps_utf8_bom() {
    let bytes = b"\xEF\xBB\xBFkey=value\n";
    let decoded = decode_text(bytes, "utf-8");
    assert!(decoded.format.bom);
    assert_eq!(decoded.text, "key=value\n");
    assert_eq!(
        encode_text(&decoded.text, &decoded.format).expect("encode"),
        bytes
    );
}

#[test]
fn falls_back_for_non_utf8_bytes() {
    // "中文" in GBK.
    let bytes = [0xD6, 0xD0, 0xCE, 0xC4, b'\n'];
    let decoded = decode_text(&bytes, "gbk");
    assert_eq!(decoded.text, "中文\n");
    assert_eq!(decoded.format.encoding, "GBK");
    assert_eq!(
        encode_text(&decoded.text, &decoded.format).expect("encode"),
        bytes
    );
}

#[test]
fn decodes_and_encodes_utf16_with_bom() {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in "hi\r\n".encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let decoded = decode_text(&bytes, "utf-8");
    assert_eq!(decoded.text, "hi\n");
    assert_eq!(decoded.format.encoding, "UTF-16LE");
    assert_eq!(
        encode_text(&decoded.text, &decoded.format).expect("encode"),
        bytes
    );
}

#[test]
fn reports_unmappable_characters_instead_of_losing_them() {
    let format = TextFormat {
        encoding: "windows-1252".into(),
        ..TextFormat::default()
    };
    let error = encode_text("中", &format).expect_err("unmappable");
    assert_eq!(error.code(), "vfs.encoding.unmappable");
}

#[test]
fn picks_the_dominant_separator_for_mixed_files() {
    let decoded = decode_text(b"a\r\nb\r\nc\nd\r", "utf-8");
    assert_eq!(decoded.format.line_separator, LineSeparator::CrLf);
    assert_eq!(decoded.text, "a\nb\nc\nd\n");
}

#[test]
fn flags_lossy_decoding() {
    let decoded = decode_text(&[0xFF, 0xFE, 0x00], "utf-8");
    assert!(!decoded.text.is_empty());
    let invalid = decode_text(&[b'a', 0xC3], "utf-8");
    assert!(invalid.lossy);
}
