use super::*;

#[test]
fn the_words_are_sorted() {
    assert!(KEYWORDS.is_sorted());
    assert!(is_keyword("engine") && is_keyword("SELECT") && !is_keyword("status"));
}
