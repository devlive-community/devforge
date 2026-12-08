use super::parse;

#[test]
fn elements_keep_their_text_and_children() {
    let root = parse(
        "<?xml version=\"1.0\"?>\n<!-- c --><project xmlns=\"x\"><a:b>one &amp; two</a:b><empty/><c><![CDATA[<raw>]]></c></project>",
    )
    .expect("root");
    assert_eq!(root.name, "project");
    assert_eq!(root.text_at(&["b"]), Some("one & two"));
    assert_eq!(root.child("empty").map(|e| e.text.as_str()), Some(""));
    assert_eq!(root.text_at(&["empty"]), None);
    assert_eq!(root.text_at(&["c"]), Some("<raw>"));
}

#[test]
fn broken_markup_still_reads_what_it_can() {
    let root = parse("<project><a>1</a><b><c>2</project>").expect("root");
    assert_eq!(root.text_at(&["a"]), Some("1"));
    assert_eq!(root.text_at(&["b", "c"]), Some("2"));
    let root = parse("<project><a>1</x><b>2</b>").expect("root");
    assert_eq!(root.text_at(&["a"]), Some("1"));
    assert_eq!(root.text_at(&["a", "b"]), Some("2"));
    assert_eq!(parse("no markup"), None);
}

#[test]
fn character_references_are_read() {
    let root = parse("<p>&#65;&#x42;&lt;&unknown;</p>").expect("root");
    assert_eq!(root.text, "AB<&unknown;");
}
