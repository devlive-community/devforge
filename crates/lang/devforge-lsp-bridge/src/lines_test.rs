use super::{LineIndex, Position, Range};

fn at(line: u32, character: u32) -> Position {
    Position { line, character }
}

#[test]
fn offsets_and_positions_agree() {
    // "é" is one UTF-16 unit, "😀" two.
    let text = "ab\r\né😀x\ny";
    let index = LineIndex::new(text);
    assert_eq!(index.line_count(), 3);
    assert_eq!(index.len(), text.encode_utf16().count());
    assert_eq!(index.position(0), at(0, 0));
    assert_eq!(index.position(4), at(1, 0));
    assert_eq!(index.position(5), at(1, 1));
    assert_eq!(index.position(7), at(1, 3));
    assert_eq!(index.offset(at(0, 9)), 2);
    assert_eq!(index.position(9), at(2, 0));
    assert_eq!(index.position(99), at(2, 1));
    // Offset 3 lies inside the "\r\n" pair, which has no position of its own.
    for offset in (0..=index.len()).filter(|o| *o != 3) {
        assert_eq!(index.offset(index.position(offset)), offset, "{offset}");
    }
}

#[test]
fn positions_past_a_line_end_stop_at_it() {
    let index = LineIndex::new("one\ntwo");
    assert_eq!(index.offset(at(0, 50)), 3);
    assert_eq!(index.offset(at(9, 0)), 7);
    assert_eq!(
        index.offsets(Range {
            start: at(1, 2),
            end: at(0, 1)
        }),
        (1, 6)
    );
}

#[test]
fn a_lone_carriage_return_ends_a_line() {
    let index = LineIndex::new("a\rb");
    assert_eq!(index.position(2), at(1, 0));
    assert!(!index.is_empty());
    assert!(LineIndex::new("").is_empty());
}
