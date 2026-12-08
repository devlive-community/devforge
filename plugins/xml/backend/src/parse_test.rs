use super::{MarkupKind, parse};

fn keys(text: &str) -> Vec<(&'static str, String)> {
    parse(text)
        .problems
        .iter()
        .map(|p| (p.key, text[p.span.clone()].to_string()))
        .collect()
}

#[test]
fn a_well_formed_document_reads_without_problems() {
    let text = "<?xml version=\"1.0\"?>\n<!-- top -->\n<project a='1' b=\"x y\">\n  <groupId>org.example</groupId>\n  <empty/>\n  <![CDATA[ <raw> ]]>\n</project>\n";
    let document = parse(text);
    assert!(document.problems.is_empty(), "{:?}", document.problems);
    assert_eq!(document.roots.len(), 1);
    let project = &document.roots[0];
    assert_eq!(project.name, "project");
    assert_eq!(&text[project.name_span.clone()], "project");
    assert_eq!(
        &text[project.start..project.end],
        &text[text.find("<project").expect("present")..text.len() - 1]
    );
    let close = project.close.as_ref().expect("closed");
    assert_eq!(&text[close.span.clone()], "</project>");
    assert_eq!(project.attributes.len(), 2);
    assert_eq!(
        &text[project.attributes[1].value_span.clone().expect("present")],
        "\"x y\""
    );
    assert_eq!(project.children.len(), 2);
    let group = &project.children[0];
    assert_eq!(&text[group.text.clone().expect("present")], "org.example");
    assert!(project.children[1].self_closing);
    // The CDATA section makes the project's content more than text.
    assert_eq!(project.text, None);
    let kinds: Vec<_> = document.markup.iter().map(|m| m.kind).collect();
    assert_eq!(
        kinds,
        [
            MarkupKind::Instruction,
            MarkupKind::Comment,
            MarkupKind::Cdata
        ]
    );
}

#[test]
fn a_doctype_with_an_internal_subset_is_one_declaration() {
    let text = "<!DOCTYPE note [\n  <!ENTITY a \"x>y\">\n]>\n<note/>";
    let document = parse(text);
    assert!(document.problems.is_empty(), "{:?}", document.problems);
    assert_eq!(document.markup[0].kind, MarkupKind::Doctype);
    assert_eq!(
        &text[document.markup[0].span.clone()],
        &text[..text.find("\n<note").expect("present")]
    );
    assert_eq!(document.roots[0].name, "note");
}

#[test]
fn an_element_left_open_is_reported_and_closed_by_its_parent() {
    let text = "<a>\n  <b>\n</a>";
    assert_eq!(keys(text), [("xml.unclosed", "b".to_string())]);
    let document = parse(text);
    let a = &document.roots[0];
    assert!(a.close.is_some());
    assert_eq!(a.children[0].end, text.find("</a>").expect("present"));
}

#[test]
fn a_stray_end_tag_and_elements_open_at_the_end_are_reported() {
    assert_eq!(
        keys("<a></b></a>"),
        [("xml.unexpected-close", "b".to_string())]
    );
    assert_eq!(
        keys("<a><b>"),
        [
            ("xml.unclosed", "b".to_string()),
            ("xml.unclosed", "a".to_string())
        ]
    );
}

#[test]
fn broken_tags_and_attributes_are_reported_and_reading_goes_on() {
    assert_eq!(
        keys("<a x='1' x='2'/>"),
        [("xml.duplicate-attribute", "x".to_string())]
    );
    assert_eq!(
        keys("<a x/>"),
        [("xml.attribute-value-missing", "x".to_string())]
    );
    assert_eq!(
        keys("<a x=1/>"),
        [("xml.attribute-value-missing", "x".to_string())]
    );
    assert_eq!(
        keys("<a\n<b/></a>").first().map(|k| k.0),
        Some("xml.tag-unterminated")
    );
    assert_eq!(keys("<a>< b</a>")[0].0, "xml.name-expected");
    assert_eq!(keys("<a x='1/>")[0].0, "xml.attribute-unterminated");
}

#[test]
fn unterminated_markup_runs_to_the_end() {
    assert_eq!(keys("<a/><!-- open")[0].0, "xml.comment-unterminated");
    assert_eq!(keys("<a><![CDATA[ x</a>")[0].0, "xml.cdata-unterminated");
    assert_eq!(keys("<?xml ")[0].0, "xml.instruction-unterminated");
    assert_eq!(keys("<!DOCTYPE a")[0].0, "xml.declaration-unterminated");
}

#[test]
fn a_document_has_one_root_and_no_text_beside_it() {
    assert_eq!(keys("<a/><b/>"), [("xml.multiple-roots", "b".to_string())]);
    assert_eq!(keys("x<a/>"), [("xml.text-outside-root", "x".to_string())]);
}

#[test]
fn names_may_hold_any_letters() {
    let text = "<é:名 ä='ö'>文</é:名>";
    let document = parse(text);
    assert!(document.problems.is_empty(), "{:?}", document.problems);
    assert_eq!(document.roots[0].name, "é:名");
    assert_eq!(
        &text[document.roots[0].text.clone().expect("present")],
        "文"
    );
}
