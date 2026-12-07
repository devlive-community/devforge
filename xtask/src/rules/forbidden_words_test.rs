use std::path::Path;

use super::{find_forbidden, is_exempt};

#[test]
fn flags_comparison_phrases_case_insensitively() {
    assert_eq!(find_forbidden("// works like IntelliJ"), Some("intellij"));
    assert_eq!(find_forbidden("feat: 对标某产品的索引"), Some("对标"));
    assert_eq!(find_forbidden("a VSCode-style palette"), Some("vscode"));
    assert_eq!(find_forbidden("a clone of another tool"), Some("clone of"));
}

#[test]
fn flags_uppercase_product_word_only_as_whole_word() {
    assert_eq!(find_forbidden("an IDEA alternative"), Some("IDEA"));
    assert_eq!(find_forbidden("a good idea"), None);
    assert_eq!(find_forbidden("IDEAS_TABLE"), None);
}

#[test]
fn accepts_neutral_text() {
    assert_eq!(find_forbidden("Eclipse Temurin is a JDK vendor"), None);
    assert_eq!(find_forbidden("plugin manager for DevForge"), None);
}

#[test]
fn honours_allow_marker_with_reason() {
    let line = "importer for IntelliJ code style XML // df-allow: forbidden-words file format name";
    assert_eq!(find_forbidden(line), None);
    let missing_reason = "IntelliJ // df-allow: forbidden-words";
    assert_eq!(find_forbidden(missing_reason), Some("intellij"));
}

#[test]
fn leaves_vendored_third_party_code_alone() {
    assert!(is_exempt(Path::new("plugins/terminal/ui/vendor/xterm.css")));
    assert!(is_exempt(Path::new("vendor/lib.js")));
    assert!(!is_exempt(Path::new("plugins/terminal/ui/terminal.js")));
    assert!(!is_exempt(Path::new("docs/vendors.md")));
}
