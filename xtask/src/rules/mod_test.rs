use super::is_allowed;

#[test]
fn allow_marker_requires_matching_rule_and_reason() {
    assert!(is_allowed(
        "x // df-allow: forbidden-words vendor name",
        "forbidden-words"
    ));
    assert!(!is_allowed(
        "x // df-allow: forbidden-words",
        "forbidden-words"
    ));
    assert!(!is_allowed(
        "x // df-allow: layer-deps reason",
        "forbidden-words"
    ));
    assert!(!is_allowed("plain line", "forbidden-words"));
}
