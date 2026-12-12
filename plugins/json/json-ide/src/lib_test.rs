use std::sync::Arc;

use devforge_json_schema::SchemaSet;
use serde_json::json;

use super::{Document, Leniency, OutlineNode, SchemaRef, Span, unescape};

fn analyze(text: &str) -> super::Structure {
    Document::parse(text).analyze(Leniency::default(), None).0
}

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

fn found<'a>(
    text: &'a str,
    structure: &super::Structure,
) -> Vec<(&'static str, &'static str, &'a str)> {
    structure
        .diagnostics
        .iter()
        .map(|d| (d.key, d.severity, &text[d.start..d.end]))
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
fn keys_strings_numbers_and_words_are_colored() {
    let text = "{\"a\": \"x\", \"b\": [1.5, true, null] // c\n}";
    assert_eq!(styled(text, "property"), ["\"a\"", "\"b\""]);
    assert_eq!(styled(text, "string"), ["\"x\""]);
    assert_eq!(styled(text, "number"), ["1.5"]);
    assert_eq!(styled(text, "keyword"), ["true", "null"]);
    assert_eq!(styled(text, "comment"), ["// c"]);
}

#[test]
fn the_outline_nests_keys_and_items() {
    let outline = analyze("{\"name\": \"app\", \"list\": [1, {\"k\": \"v\"}], \"o\": {}}").outline;
    assert_eq!(names(&outline), ["name = app", "list", "o"]);
    assert_eq!(names(&outline[1].children), ["[0] = 1", "[1]"]);
    assert_eq!(names(&outline[1].children[1].children), ["k = v"]);
}

#[test]
fn objects_arrays_and_comment_blocks_fold() {
    let text = "// a\n// b\n{\n  \"x\": [\n    1\n  ],\n  \"y\": {}\n}";
    let folds = analyze(text).folds;
    let shown: Vec<&str> = folds.iter().map(|f| &text[f.start..f.end]).collect();
    assert_eq!(
        shown,
        [
            "// a\n// b",
            "{\n  \"x\": [\n    1\n  ],\n  \"y\": {}\n}",
            "[\n    1\n  ]"
        ]
    );
}

#[test]
fn comments_and_trailing_commas_depend_on_the_file() {
    let text = "{\"a\": 1, // c\n}";
    let strict = Document::parse(text).analyze(Leniency::default(), None).0;
    assert_eq!(
        found(text, &strict),
        [
            ("json.trailing-comma", "warning", ","),
            ("json.comment-not-allowed", "warning", "// c")
        ]
    );
    let lenient = Leniency {
        comments: true,
        trailing_commas: true,
    };
    assert!(
        Document::parse(text)
            .analyze(lenient, None)
            .0
            .diagnostics
            .is_empty()
    );
}

#[test]
fn syntax_errors_and_duplicate_keys() {
    let text = "{\"a\": 1, \"a\": [2, 3}";
    assert_eq!(
        found(text, &analyze(text)),
        [
            ("json.duplicate-key", "warning", "\"a\""),
            ("json.unclosed-array", "error", "}")
        ]
    );
    let text = "{\"a\": 1 \"b\": tru}";
    assert_eq!(
        found(text, &analyze(text)),
        [
            ("json.comma-expected", "error", "1"),
            ("json.unknown-word", "error", "tru")
        ]
    );
}

#[test]
fn the_declared_schema_is_read_and_left_out_of_the_check() {
    let text =
        "{\"$schema\": \"https://example.com/s.json\", \"port\": \"80\", \"extra\": {\"x\": 1}}";
    let document = Document::parse(text);
    let (declared, at) = document.declared_schema().expect("declared");
    assert_eq!(declared, "https://example.com/s.json");
    assert_eq!(&text[at.start..at.end], "\"https://example.com/s.json\"");
    let mut set = SchemaSet::new();
    set.insert(
        "https://example.com/s.json",
        Arc::new(json!({
            "properties": {"port": {"type": "integer"}, "extra": {"required": ["y"]}},
            "additionalProperties": false,
            "required": ["name"],
        })),
    );
    let schema = SchemaRef {
        set: &set,
        url: "https://example.com/s.json",
    };
    let (structure, missing) = document.analyze(Leniency::default(), Some(schema));
    assert!(missing.is_empty());
    assert_eq!(
        found(text, &structure),
        [
            ("json.schema.required", "warning", "{"),
            ("json.schema.type", "warning", "\"80\""),
            ("json.schema.required", "warning", "\"extra\""),
        ]
    );
    assert_eq!(structure.diagnostics[1].params["expected"], "integer");
}

#[test]
fn a_schema_not_loaded_yet_is_listed() {
    let set = SchemaSet::new();
    let schema = SchemaRef {
        set: &set,
        url: "https://example.com/none.json",
    };
    let (_, missing) = Document::parse("{}").analyze(Leniency::default(), Some(schema));
    assert_eq!(missing, ["https://example.com/none.json"]);
}

#[test]
fn strings_unescape() {
    assert_eq!(unescape(r#""a\n\"é😀""#), "a\n\"é😀");
    assert_eq!(unescape("'it\\'s'"), "it's");
    assert_eq!(unescape(r#""\ud83d""#), "\u{fffd}");
}

#[test]
fn quoted_text_and_bracket_insides_are_selection_ranges() {
    let text = "{\n\"k\": \"v\"\n}";
    let ranges = analyze(text).ranges;
    assert!(ranges.contains(&Span { start: 3, end: 4 }));
    assert!(ranges.contains(&Span { start: 1, end: 11 }));
}

#[test]
fn anything_is_analyzed_without_panicking() {
    for text in [
        "",
        "{",
        "}",
        "[,]",
        "{\"a\"}",
        "{:}",
        "\"",
        "/*",
        "1 2",
        "{\"$schema\": 1}",
        "\u{feff}[]",
    ] {
        let set = SchemaSet::new();
        Document::parse(text).analyze(
            Leniency::default(),
            Some(SchemaRef {
                set: &set,
                url: "s",
            }),
        );
    }
}
