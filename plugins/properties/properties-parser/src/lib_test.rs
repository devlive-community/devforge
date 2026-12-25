use devforge_properties_syntax::kinds::{KEY, PROPERTY, VALUE};
use devforge_syntax::NodeOrToken;

use super::{parse, unescape};

#[test]
fn each_line_is_a_property() {
    let text = "a=1\n\nb\n=c\n# end";
    let parse = parse(text);
    assert!(parse.errors.is_empty());
    let root = parse.syntax();
    assert_eq!(root.text(), text);
    let properties: Vec<(Option<String>, Option<String>)> = root
        .children()
        .filter(|n| n.kind() == PROPERTY)
        .map(|p| {
            let part = |kind| {
                p.children_with_tokens()
                    .filter_map(NodeOrToken::into_token)
                    .find(|t| t.kind() == kind)
                    .map(|t| t.text().to_string())
            };
            (part(KEY), part(VALUE))
        })
        .collect();
    assert_eq!(
        properties,
        [
            (Some("a".into()), Some("1".into())),
            (Some("b".into()), None),
            (None, Some("c".into())),
        ]
    );
}

#[test]
fn keys_and_values_unescape_as_java_reads_them() {
    assert_eq!(unescape("a\\=b\\ c"), "a=b c");
    assert_eq!(unescape("x\\\n    y"), "xy");
    assert_eq!(unescape("x\\\r\n\ty"), "xy");
    assert_eq!(unescape("\\u4e2d\\t\\q"), "中\tq");
    assert_eq!(unescape("\\u12"), "\\u12");
    assert_eq!(unescape("\\ud83d\\ude00 \\ud83d"), "😀 \u{fffd}");
}

#[test]
fn every_text_reads_back_whole() {
    for text in [
        "",
        "\\",
        "a\\",
        "a=\\\n",
        "\r",
        "\r\r\n",
        " ",
        "#",
        "k:",
        "中文=值\\u",
    ] {
        assert_eq!(parse(text).syntax().text(), text);
    }
}
