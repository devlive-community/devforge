use super::{TextBuffer, TextEdit};
use crate::{TextRange, TextSize};

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(start.into(), end.into())
}

#[test]
fn applies_single_edits() {
    let mut buffer = TextBuffer::new("hello world");
    buffer
        .apply(&TextEdit::replace(range(6, 11), "rope"))
        .expect("replace");
    buffer
        .apply(&TextEdit::insert(TextSize::new(0), ">> "))
        .expect("insert");
    buffer
        .apply(&TextEdit::delete(range(3, 9)))
        .expect("delete");
    assert_eq!(buffer.to_string(), ">> rope");
    assert_eq!(buffer.len(), TextSize::new(7));
}

#[test]
fn applies_batches_relative_to_the_original_text() {
    let mut buffer = TextBuffer::new("let a = 1;\nlet b = 2;\n");
    let edits = [
        TextEdit::replace(range(15, 16), "beta"),
        TextEdit::replace(range(4, 5), "alpha"),
        TextEdit::insert(TextSize::new(22), "// end\n"),
    ];
    buffer.apply_all(&edits).expect("batch");
    assert_eq!(
        buffer.to_string(),
        "let alpha = 1;\nlet beta = 2;\n// end\n"
    );
    assert_eq!(buffer.line_count(), 4);
}

#[test]
fn rejects_overlapping_batches_without_changing_text() {
    let mut buffer = TextBuffer::new("abcdef");
    let edits = [
        TextEdit::delete(range(0, 3)),
        TextEdit::replace(range(2, 4), "x"),
    ];
    let error = buffer.apply_all(&edits).expect_err("overlap");
    assert_eq!(error.code(), "text.edits.overlapping");
    assert_eq!(buffer.to_string(), "abcdef");
}

#[test]
fn rejects_out_of_bounds_and_split_characters_atomically() {
    let mut buffer = TextBuffer::new("中文");
    let out = buffer
        .apply(&TextEdit::insert(TextSize::new(7), "x"))
        .expect_err("out of bounds");
    assert_eq!(out.code(), "text.range.out-of-bounds");

    let edits = [
        TextEdit::insert(TextSize::new(0), "ok"),
        TextEdit::delete(range(1, 3)),
    ];
    let split = buffer.apply_all(&edits).expect_err("split");
    assert_eq!(split.code(), "text.range.not-char-boundary");
    assert_eq!(buffer.to_string(), "中文");
}

#[test]
fn slices_by_byte_range() {
    let buffer = TextBuffer::new("a中b");
    assert_eq!(buffer.slice(range(1, 4)).expect("slice"), "中");
    assert!(buffer.slice(range(1, 2)).is_err());
}

#[test]
fn converts_between_bytes_and_utf16() {
    // "a" 1 byte / 1 unit, "é" 2 / 1, "中" 3 / 1, "😀" 4 / 2.
    let buffer = TextBuffer::new("aé中😀b");
    assert_eq!(buffer.len_utf16(), 6);
    let pairs = [(0, 0), (1, 1), (3, 2), (6, 3), (10, 5), (11, 6)];
    for (byte, unit) in pairs {
        assert_eq!(
            buffer.offset_of_utf16(unit).expect("to bytes"),
            TextSize::new(byte),
            "unit {unit}"
        );
        assert_eq!(
            buffer
                .utf16_of_offset(TextSize::new(byte))
                .expect("to units"),
            unit,
            "byte {byte}"
        );
    }
    assert_eq!(
        buffer.offset_of_utf16(4).expect_err("half an emoji").code(),
        "text.utf16.inside-surrogate-pair"
    );
    assert_eq!(
        buffer.offset_of_utf16(7).expect_err("past the end").code(),
        "text.utf16.out-of-bounds"
    );
    assert_eq!(
        buffer
            .utf16_of_offset(TextSize::new(2))
            .expect_err("inside é")
            .code(),
        "text.range.not-char-boundary"
    );
}
