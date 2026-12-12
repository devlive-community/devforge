use super::{Span, analyze};

const TEXT: &str = "# Server\n# settings\nserver.port = 8080\nserver.name: a\\\n    b\n\n# one\nserver.port=9090\nbad=\\u12\n";

fn at(needle: &str) -> usize {
    TEXT.find(needle).expect("in the text")
}

#[test]
fn comment_blocks_and_continued_values_fold() {
    let structure = analyze(TEXT);
    assert_eq!(
        structure.folds,
        [
            Span {
                start: 0,
                end: at("\nserver.port")
            },
            Span {
                start: at("a\\"),
                end: at("\n\n")
            },
        ]
    );
}

#[test]
fn the_outline_lists_properties_with_their_values() {
    let structure = analyze(TEXT);
    let entries: Vec<(&str, Option<&str>)> = structure
        .outline
        .iter()
        .map(|n| (n.name.as_str(), n.detail.as_deref()))
        .collect();
    assert_eq!(
        entries,
        [
            ("server.port", Some("8080")),
            ("server.name", Some("ab")),
            ("server.port", Some("9090")),
            ("bad", Some("\\u12")),
        ]
    );
    assert!(structure.outline.iter().all(|n| n.kind == "property"));
}

#[test]
fn a_key_given_twice_and_a_bad_escape_are_reported() {
    let structure = analyze(TEXT);
    let problems: Vec<(&str, &str, usize)> = structure
        .diagnostics
        .iter()
        .map(|d| (d.key, d.severity, d.start))
        .collect();
    assert_eq!(
        problems,
        [
            (
                "properties.duplicate-key",
                "warning",
                at("server.port=9090")
            ),
            ("properties.bad-unicode-escape", "error", at("\\u12")),
        ]
    );
    assert_eq!(structure.diagnostics[0].params["name"], "server.port");
}

#[test]
fn keys_values_and_comments_are_colored() {
    let structure = analyze("# c\nk=v\n");
    let styles: Vec<(&str, Vec<usize>)> = structure
        .highlights
        .iter()
        .map(|h| (h.style, h.spans.clone()))
        .collect();
    assert_eq!(
        styles,
        [
            ("comment", vec![0, 3]),
            ("property", vec![4, 5]),
            ("string", vec![6, 7])
        ]
    );
    assert!(structure.ranges.contains(&Span { start: 4, end: 7 }));
}
