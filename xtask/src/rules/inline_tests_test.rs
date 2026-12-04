use super::find_inline_test_modules;

#[test]
fn flags_inline_test_module() {
    let text = "fn a() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n";
    assert_eq!(find_inline_test_modules(text), vec![4]);
}

#[test]
fn flags_inline_module_after_extra_attributes() {
    let text = "#[cfg(test)]\n#[allow(clippy::unwrap_used)]\npub mod checks{\n}\n";
    assert_eq!(find_inline_test_modules(text), vec![3]);
}

#[test]
fn accepts_module_in_separate_file() {
    let text = "#[cfg(test)]\n#[path = \"a_test.rs\"]\nmod tests;\n";
    assert!(find_inline_test_modules(text).is_empty());
}

#[test]
fn ignores_non_test_inline_modules() {
    let text = "mod helpers {\n    pub fn x() {}\n}\n";
    assert!(find_inline_test_modules(text).is_empty());
}

#[test]
fn honours_allow_marker() {
    let text = "#[cfg(test)]\nmod tests { // df-allow: rust-inline-tests generated code\n}\n";
    assert!(find_inline_test_modules(text).is_empty());
}
