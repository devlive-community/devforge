use super::{LineCol, LineIndex, Utf16LineCol};
use crate::{TextRange, TextSize};

fn lc(line: u32, col: u32) -> LineCol {
    LineCol { line, col }
}

fn wide(line: u32, col: u32) -> Utf16LineCol {
    Utf16LineCol { line, col }
}

#[test]
fn maps_offsets_to_lines_and_back() {
    let index = LineIndex::new("ab\ncd\r\n\nef");
    assert_eq!(index.line_count(), 4);
    assert_eq!(index.line_col(TextSize::new(0)), Some(lc(0, 0)));
    assert_eq!(index.line_col(TextSize::new(2)), Some(lc(0, 2)));
    assert_eq!(index.line_col(TextSize::new(3)), Some(lc(1, 0)));
    assert_eq!(index.line_col(TextSize::new(7)), Some(lc(2, 0)));
    assert_eq!(index.line_col(TextSize::new(10)), Some(lc(3, 2)));
    assert_eq!(index.line_col(TextSize::new(11)), None);
    assert_eq!(index.offset(lc(1, 1)), Some(TextSize::new(4)));
    assert_eq!(index.offset(lc(3, 2)), Some(TextSize::new(10)));
    assert_eq!(index.offset(lc(3, 3)), None);
    assert_eq!(index.offset(lc(4, 0)), None);
    assert_eq!(
        index.line_range(1),
        Some(TextRange::new(3.into(), 7.into()))
    );
}

#[test]
fn handles_empty_text_and_trailing_newline() {
    let empty = LineIndex::new("");
    assert!(empty.is_empty());
    assert_eq!(empty.line_count(), 1);
    assert_eq!(empty.line_col(TextSize::ZERO), Some(lc(0, 0)));

    let trailing = LineIndex::new("a\n");
    assert_eq!(trailing.line_count(), 2);
    assert_eq!(trailing.line_col(TextSize::new(2)), Some(lc(1, 0)));
}

#[test]
fn converts_columns_for_multibyte_and_astral_characters() {
    // "中" is 3 bytes / 1 unit, "😀" is 4 bytes / 2 units, "é" is 2 bytes / 1 unit.
    let index = LineIndex::new("x\n中😀é!");
    assert_eq!(index.to_utf16(lc(1, 0)), wide(1, 0));
    assert_eq!(index.to_utf16(lc(1, 3)), wide(1, 1));
    assert_eq!(index.to_utf16(lc(1, 7)), wide(1, 3));
    assert_eq!(index.to_utf16(lc(1, 9)), wide(1, 4));
    assert_eq!(index.to_utf16(lc(1, 10)), wide(1, 5));

    assert_eq!(index.to_utf8(wide(1, 1)), Some(lc(1, 3)));
    assert_eq!(index.to_utf8(wide(1, 3)), Some(lc(1, 7)));
    assert_eq!(index.to_utf8(wide(1, 5)), Some(lc(1, 10)));
    assert_eq!(index.to_utf8(wide(1, 2)), None, "inside the surrogate pair");
    assert_eq!(index.to_utf8(wide(0, 1)), Some(lc(0, 1)));
}

#[test]
fn rejects_offsets_inside_a_character() {
    let index = LineIndex::new("中a");
    assert_eq!(index.offset(lc(0, 1)), None);
    assert_eq!(index.offset(lc(0, 3)), Some(TextSize::new(3)));
}

#[test]
fn utf16_round_trip_over_every_char_boundary() {
    let text = "fn 主() {\n    let s = \"😀é\";\n}\n";
    let index = LineIndex::new(text);
    for (offset, _) in text.char_indices() {
        let position = index
            .line_col(TextSize::of(&text[..offset]))
            .expect("in range");
        let back = index.to_utf8(index.to_utf16(position)).expect("boundary");
        assert_eq!(back, position);
    }
}
