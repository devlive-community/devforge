use super::{TextRange, TextSize};

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(start.into(), end.into())
}

#[test]
fn measures_and_slices() {
    let text = "hello world";
    assert_eq!(TextSize::of(text), TextSize::new(11));
    assert_eq!(&text[range(6, 11)], "world");
    assert_eq!(range(6, 11).len(), TextSize::new(5));
    assert!(range(3, 3).is_empty());
}

#[test]
fn containment_respects_half_open_end() {
    let r = range(2, 5);
    assert!(r.contains(2.into()));
    assert!(!r.contains(5.into()));
    assert!(r.contains_inclusive(5.into()));
    assert!(r.contains_range(range(3, 5)));
    assert!(!r.contains_range(range(1, 3)));
}

#[test]
fn intersects_and_covers() {
    assert_eq!(range(0, 5).intersect(range(3, 8)), Some(range(3, 5)));
    assert_eq!(range(0, 3).intersect(range(3, 8)), Some(range(3, 3)));
    assert_eq!(range(0, 2).intersect(range(3, 8)), None);
    assert_eq!(range(4, 6).cover(range(1, 2)), range(1, 6));
}

#[test]
fn shifts_with_overflow_check() {
    assert_eq!(range(1, 2).checked_add(10.into()), Some(range(11, 12)));
    assert_eq!(range(1, u32::MAX).checked_add(1.into()), None);
}

#[test]
#[should_panic(expected = "invalid text range")]
fn rejects_reversed_ranges() {
    let _ = range(5, 2);
}

#[test]
fn serializes_as_plain_numbers() {
    let json = serde_json::to_string(&range(1, 4)).expect("serialize");
    assert_eq!(json, r#"{"start":1,"end":4}"#);
}
