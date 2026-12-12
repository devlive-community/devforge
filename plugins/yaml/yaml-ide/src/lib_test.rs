use super::{OutlineNode, Span, analyze};

/// The text of every span of `style`.
fn styled<'a>(text: &'a str, style: &str) -> Vec<&'a str> {
    analyze(text)
        .highlights
        .iter()
        .filter(|h| h.style == style)
        .flat_map(|h| {
            h.spans
                .chunks(2)
                .map(|s| &text[s[0]..s[1]])
                .collect::<Vec<_>>()
        })
        .collect()
}

fn names(nodes: &[OutlineNode]) -> Vec<String> {
    nodes
        .iter()
        .map(|n| match &n.detail {
            Some(detail) => format!("{} = {detail}", n.name),
            None => n.name.clone(),
        })
        .collect()
}

#[test]
fn keys_values_and_properties_are_colored() {
    let text = "# top\nname: \"app\"\nport: 8080\nratio: -1.5e3\non: true\nnil: ~\nbase: &b !!map {k: v}\nuse: *b\n---\n";
    assert_eq!(
        styled(text, "property"),
        ["name", "port", "ratio", "on", "nil", "base", "k", "use"]
    );
    assert_eq!(styled(text, "number"), ["8080", "-1.5e3"]);
    assert_eq!(styled(text, "keyword"), ["true", "~", "---"]);
    assert_eq!(styled(text, "string"), ["\"app\"", "v"]);
    assert_eq!(styled(text, "annotation"), ["&b", "*b"]);
    assert_eq!(styled(text, "type"), ["!!map"]);
    assert_eq!(styled(text, "comment"), ["# top"]);
}

#[test]
fn the_outline_nests_keys_and_names_items() {
    let text = "server:\n  port: 80\n  hosts:\n    - a.example\n    - name: b\n      port: 81\nflag: yes\n";
    let outline = analyze(text).outline;
    assert_eq!(names(&outline), ["server", "flag = yes"]);
    assert_eq!(names(&outline[0].children), ["port = 80", "hosts"]);
    let hosts = &outline[0].children[1].children;
    assert_eq!(names(hosts), ["a.example", "name: b"]);
    assert_eq!(names(&hosts[1].children), ["name = b", "port = 81"]);
    assert_eq!(outline[0].kind, "property");
    assert_eq!(hosts[0].kind, "field");
}

#[test]
fn several_documents_each_get_an_outline_node() {
    let outline = analyze("a: 1\n---\nb: 2\n").outline;
    assert_eq!(names(&outline), ["---", "---"]);
    assert_eq!(names(&outline[1].children), ["b = 2"]);
}

#[test]
fn entries_items_block_scalars_and_comment_blocks_fold() {
    let text = "# one\n# two\na:\n  b: 1\nc: |\n  x\n  y\nd: [1,\n  2]\ne: 1\n";
    let folds = analyze(text).folds;
    let shown: Vec<&str> = folds.iter().map(|f| &text[f.start..f.end]).collect();
    assert_eq!(
        shown,
        [
            "# one\n# two",
            "a:\n  b: 1",
            "c: |\n  x\n  y",
            "|\n  x\n  y",
            "d: [1,\n  2]",
            "[1,\n  2]"
        ]
    );
}

#[test]
fn duplicate_keys_and_unknown_aliases_are_reported() {
    let text = "a: 1\nb: &x 2\na: 3\nc: *x\nd: *y\nm: {k: 1, k: 2}\n";
    let diagnostics = analyze(text).diagnostics;
    let found: Vec<(&str, &str, &str)> = diagnostics
        .iter()
        .map(|d| (d.key, d.severity, &text[d.start..d.end]))
        .collect();
    assert_eq!(
        found,
        [
            ("yaml.duplicate-key", "warning", "a"),
            ("yaml.unknown-anchor", "error", "*y"),
            ("yaml.duplicate-key", "warning", "k"),
        ]
    );
    assert_eq!(diagnostics[0].params["name"], "a");
}

#[test]
fn parse_errors_cover_a_token_on_one_line() {
    let text = "a: 1\n   b: 2\nc: \"open\nd: 1\n";
    let found: Vec<(&str, &str)> = analyze(text)
        .diagnostics
        .iter()
        .map(|d| (d.key, &text[d.start..d.end]))
        .collect();
    assert_eq!(
        found,
        [
            ("yaml.bad-indentation", "b"),
            ("yaml.unterminated-string", "\"open")
        ]
    );
}

#[test]
fn quoted_text_is_a_selection_range() {
    let text = "k: 'v w'\n";
    let ranges = analyze(text).ranges;
    assert!(ranges.contains(&Span { start: 4, end: 7 }));
    assert!(ranges.contains(&Span { start: 0, end: 8 }));
}

#[test]
fn anything_is_analyzed_without_panicking() {
    for text in [
        "",
        "-",
        ":",
        "? a\n: b",
        "[",
        "{a: [}",
        "\"",
        "k: |",
        "*",
        "&",
        "---\n...",
        "a: b: c",
        "\u{feff}a: 1",
    ] {
        analyze(text);
    }
}
