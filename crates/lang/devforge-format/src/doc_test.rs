use super::{Doc, blank_line, concat, group, hard_line, indent, line, literal, nil, text};

#[test]
fn composites_know_whether_they_must_break() {
    assert!(!group([text("a"), line(), text("b")]).breaks());
    assert!(group([text("a"), indent([hard_line(), text("b")])]).breaks());
    assert!(concat([text("a"), blank_line()]).breaks());
    assert!(literal("/* a\n b */").breaks());
    assert!(!literal("/* a */").breaks());
}

#[test]
fn empty_parts_vanish() {
    assert_eq!(text(""), Doc::Nil);
    assert_eq!(concat([nil(), text("a"), nil()]), text("a"));
    assert_eq!(concat([nil()]), Doc::Nil);
}
