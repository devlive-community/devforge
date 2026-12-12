use devforge_syntax::{SyntaxNode, WalkEvent};

use super::parse;

/// The nodes of the tree, nested, with the text of their tokens.
fn shape(node: &SyntaxNode) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for event in node.preorder_with_tokens() {
        match event {
            WalkEvent::Enter(element) => {
                if let Some(token) = element.as_token() {
                    if token.kind() != devforge_yaml_syntax::kinds::WHITESPACE {
                        out.push_str(&format!("{}{:?}\n", "  ".repeat(depth), token.text()));
                    }
                } else {
                    let name = devforge_yaml_syntax::kinds::name(element.kind()).unwrap_or("ERROR");
                    out.push_str(&format!("{}{name}\n", "  ".repeat(depth)));
                }
                depth += 1;
            }
            WalkEvent::Leave(_) => depth -= 1,
        }
    }
    out
}

fn codes(text: &str) -> Vec<&'static str> {
    parse(text).errors.iter().map(|e| e.code).collect()
}

#[test]
fn mappings_and_sequences_nest_by_indentation() {
    let text = "a:\n  b: 1\n  c:\n  - x\n  - k: v\n    l: w\nd: [1, {e: f}]\n";
    let parse = parse(text);
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    assert_eq!(
        shape(&parse.syntax()),
        "STREAM\n  DOCUMENT\n    BLOCK_MAPPING\n      MAPPING_ENTRY\n        SCALAR\n          \"a\"\n        \":\"\n        BLOCK_MAPPING\n          MAPPING_ENTRY\n            SCALAR\n              \"b\"\n            \":\"\n            SCALAR\n              \"1\"\n          MAPPING_ENTRY\n            SCALAR\n              \"c\"\n            \":\"\n            BLOCK_SEQUENCE\n              SEQUENCE_ITEM\n                \"-\"\n                SCALAR\n                  \"x\"\n              SEQUENCE_ITEM\n                \"-\"\n                BLOCK_MAPPING\n                  MAPPING_ENTRY\n                    SCALAR\n                      \"k\"\n                    \":\"\n                    SCALAR\n                      \"v\"\n                  MAPPING_ENTRY\n                    SCALAR\n                      \"l\"\n                    \":\"\n                    SCALAR\n                      \"w\"\n      MAPPING_ENTRY\n        SCALAR\n          \"d\"\n        \":\"\n        FLOW_SEQUENCE\n          \"[\"\n          SCALAR\n            \"1\"\n          \",\"\n          FLOW_MAPPING\n            \"{\"\n            FLOW_PAIR\n              SCALAR\n                \"e\"\n              \":\"\n              SCALAR\n                \"f\"\n            \"}\"\n          \"]\"\n"
    );
}

#[test]
fn plain_scalars_go_on_over_lines_and_anchors_hold_collections() {
    let text = "a: one\n  two\nb: &x\n  c: 1\nd: *x\n---\n- !t [x]\n";
    let parse = parse(text);
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    let out = shape(&parse.syntax());
    assert!(
        out.contains("SCALAR\n          \"one\"\n          \"two\"\n"),
        "{out}"
    );
    assert!(
        out.contains("BLOCK_MAPPING\n          \"&x\"\n          MAPPING_ENTRY"),
        "{out}"
    );
    assert!(out.contains("ALIAS_NODE\n          \"*x\""), "{out}");
    assert_eq!(out.matches("DOCUMENT").count(), 2);
}

#[test]
fn real_world_layouts_read_without_problems() {
    for text in [
        // A tagged value with its sequence at the key's column.
        "in: !repeat\n- !sum &types\n  - {class: vreg, go: Int8x16}\n",
        "- go: Max\n  in: &2int\n  - &int\n    go: $t\n",
        // A plain scalar whose next lines start like indicators.
        "run: productbuild --resources r\n  --sign \"x\"\n  \"H.pkg\"\n",
        "notes:\n  - Rename names, e.g.\n    - `max` -> `maximum`\n",
    ] {
        assert_eq!(codes(text), Vec::<&str>::new(), "{text}");
    }
}

#[test]
fn mistakes_are_reported_and_read_past() {
    assert_eq!(codes("a: 1\n   b: 2\nc: 3\n"), ["yaml.bad-indentation"]);
    // A flow collection runs over lines until its bracket; left open, it ends the document.
    assert_eq!(codes("a: [1, 2\nb: 3\n"), ["yaml.unclosed-flow"]);
    assert_eq!(codes("a: [1 2]\n"), Vec::<&str>::new());
    assert_eq!(codes("a: {b: 1 ] c}\n"), ["yaml.expected-comma"]);
    assert_eq!(codes("a: 1\nplain line\nb: 2\n"), ["yaml.expected-key"]);
    assert_eq!(codes("- a\nb: 1\n"), ["yaml.unexpected"]);
}

#[test]
fn every_text_reads_back_whole() {
    for text in [
        "",
        "-",
        ":",
        "?",
        "- - -",
        "a:",
        "[",
        "]",
        "{a: [}",
        "\"",
        "'",
        "|",
        "&",
        "*",
        "!",
        "---\n...\n---",
        "a: b: c",
        "  - x\n- y",
        "\t- a",
        "k: |\n\n",
        "%",
        "#",
        "a #b\n",
    ] {
        assert_eq!(parse(text).syntax().text(), text, "{text:?}");
    }
}

#[test]
fn deep_flow_collections_are_reported_not_overflowing() {
    let text = format!("{}{}", "[".repeat(1000), "]".repeat(1000));
    let parse = parse(&text);
    assert_eq!(parse.syntax().text(), text);
    assert!(parse.errors.iter().any(|e| e.code == "yaml.too-deep"));
}
