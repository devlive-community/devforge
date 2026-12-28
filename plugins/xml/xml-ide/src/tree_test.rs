use super::*;

#[test]
fn names_are_resolved_and_values_read() {
    let text =
        "<a xmlns='u' xmlns:p='v'><p:b c='1 &lt; &#50;&x;'>t<![CDATA[<]]></p:b><d xmlns=''/></a>";
    let root = parse(text).expect("root");
    assert_eq!((root.name.as_str(), root.uri.as_str()), ("a", "u"));
    let b = &root.children[0];
    assert_eq!((b.name.as_str(), b.uri.as_str()), ("b", "v"));
    assert_eq!(b.attribute("c"), Some("1 < 2&x;"));
    assert_eq!(b.text, "t<");
    assert_eq!(&text[b.text_span.start..b.text_span.end], "t");
    assert_eq!(root.children[1].uri, "");
    assert!(parse("text").is_none());
    assert!(parse("<a b=\"").is_some());
}
