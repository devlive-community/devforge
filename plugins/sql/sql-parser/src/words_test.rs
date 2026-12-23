use super::*;

#[test]
fn the_words_are_sorted() {
    assert!(RESERVED.is_sorted());
    assert!(is_reserved("where") && is_reserved("Add") && !is_reserved("name"));
}
