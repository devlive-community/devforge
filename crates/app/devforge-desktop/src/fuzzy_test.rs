use super::fuzzy_match;

fn score(query: &str, candidate: &str) -> i64 {
    fuzzy_match(query, candidate).map_or(i64::MIN, |m| m.score)
}

#[test]
fn matches_in_order_ignoring_case() {
    assert!(fuzzy_match("abc", "AxBxC").is_some());
    assert!(fuzzy_match("acb", "abc").is_none());
    assert!(fuzzy_match("", "anything").is_some_and(|m| m.score == 0));
    assert!(fuzzy_match("x", "").is_none());
    assert_eq!(
        fuzzy_match("ma", "Main.java").expect("match").positions,
        [0, 1]
    );
}

#[test]
fn prefers_word_starts_and_runs() {
    // Camel case initials beat scattered letters.
    assert!(score("uc", "UserController") > score("uc", "MusicLibrary"));
    // A run beats the same letters apart.
    assert!(score("main", "Main.java") > score("main", "MyAppInit.java"));
    // Word starts after separators.
    let m = fuzzy_match("fb", "foo/bar").expect("match");
    assert_eq!(m.positions, [0, 4]);
    // A start-of-name match beats one in the middle.
    assert!(score("app", "App.java") > score("app", "MyApp.java"));
    // Shorter wins a tie.
    assert!(score("pom", "pom.xml") > score("pom", "pom-parent-reactor.xml"));
}

#[test]
fn positions_are_utf16_offsets() {
    // "中" is one UTF-16 unit, "😀" two.
    let m = fuzzy_match("ab", "😀a中b").expect("match");
    assert_eq!(m.positions, [2, 4]);
}
