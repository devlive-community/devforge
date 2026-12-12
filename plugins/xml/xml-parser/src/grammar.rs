//! The XML grammar. Elements nest without recursion: the open ones are kept on a stack, so no
//! document is too deep to read.
//!
//! An end tag closes the open element of its name; the elements opened inside that one and
//! not closed end there, unclosed. An end tag whose name no open element has closes nothing
//! and is read as an error.

use devforge_parser_kit::{Marker, Parser};
use devforge_syntax::SyntaxKind;
use devforge_xml_syntax::kinds::{
    ATTR_VALUE, ATTRIBUTE, ELEMENT, EMPTY_TAG, EMPTY_TAG_CLOSE, END_TAG, END_TAG_OPEN, EQ, L_ANGLE,
    NAME, R_ANGLE, START_TAG, UNKNOWN,
};

/// An element whose start tag was read and whose end tag was not yet.
struct Open {
    marker: Marker,
    name: String,
}

pub(crate) fn document(p: &mut Parser<'_>) {
    let mut open: Vec<Open> = Vec::new();
    while !p.at_end() {
        match p.current() {
            L_ANGLE => {
                if let Some(element) = start_tag(p) {
                    open.push(element);
                }
            }
            END_TAG_OPEN => {
                let name = if p.nth_at(1, NAME) { p.nth_text(1) } else { "" };
                match open.iter().rposition(|element| element.name == name) {
                    Some(at) if !name.is_empty() => {
                        // Those opened inside it end here, unclosed.
                        while open.len() > at + 1 {
                            unclosed(p, &mut open);
                        }
                        end_tag(p);
                        if let Some(element) = open.pop() {
                            element.marker.complete(p, ELEMENT);
                        }
                    }
                    _ => {
                        let m = p.start();
                        if !name.is_empty() {
                            p.error("xml.unexpected-close");
                        }
                        end_tag(p);
                        m.complete(p, SyntaxKind::ERROR);
                    }
                }
            }
            _ => p.bump_any(),
        }
    }
    while !open.is_empty() {
        unclosed(p, &mut open);
    }
}

/// Ends the innermost open element without an end tag.
fn unclosed(p: &mut Parser<'_>, open: &mut Vec<Open>) {
    if let Some(element) = open.pop() {
        p.error("xml.unclosed");
        element.marker.complete(p, ELEMENT);
    }
}

/// `<name attributes>` or `<name attributes/>`: an element left open, or none if the tag
/// closed it or has no name.
fn start_tag(p: &mut Parser<'_>) -> Option<Open> {
    let element = p.start();
    let tag = p.start();
    p.bump(L_ANGLE);
    let name = if p.at(NAME) {
        let name = p.nth_text(0).to_string();
        p.bump(NAME);
        Some(name)
    } else {
        p.error("xml.name-expected");
        None
    };
    while p.at(NAME) || p.at(EQ) || p.at(ATTR_VALUE) || p.at(UNKNOWN) {
        attribute(p);
    }
    let Some(name) = name else {
        if !p.eat(R_ANGLE) {
            p.eat(EMPTY_TAG_CLOSE);
        }
        tag.complete(p, SyntaxKind::ERROR);
        element.abandon(p);
        return None;
    };
    if p.eat(EMPTY_TAG_CLOSE) {
        tag.complete(p, EMPTY_TAG);
        element.complete(p, ELEMENT);
        return None;
    }
    if !p.eat(R_ANGLE) {
        p.error("xml.tag-unterminated");
    }
    tag.complete(p, START_TAG);
    Some(Open {
        marker: element,
        name,
    })
}

/// `name="value"`; what is not an attribute is read as an error.
fn attribute(p: &mut Parser<'_>) {
    let m = p.start();
    if !p.at(NAME) {
        // The lexer reported a character that has no place in a tag.
        if !p.at(UNKNOWN) {
            p.error("xml.attribute-name-expected");
        }
        p.bump_any();
        while p.at(EQ) || p.at(ATTR_VALUE) {
            p.bump_any();
        }
        m.complete(p, SyntaxKind::ERROR);
        return;
    }
    p.bump(NAME);
    if !(p.eat(EQ) && p.eat(ATTR_VALUE)) {
        p.error("xml.attribute-value-missing");
    }
    m.complete(p, ATTRIBUTE);
}

/// `</name>`; anything else before its `>` is read as an error.
fn end_tag(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(END_TAG_OPEN);
    if !p.eat(NAME) {
        p.error("xml.name-expected");
    }
    if p.at(NAME) || p.at(EQ) || p.at(ATTR_VALUE) || p.at(UNKNOWN) {
        let extra = p.start();
        p.error("xml.end-tag-extra");
        while p.at(NAME) || p.at(EQ) || p.at(ATTR_VALUE) || p.at(UNKNOWN) {
            p.bump_any();
        }
        extra.complete(p, SyntaxKind::ERROR);
    }
    if !p.eat(R_ANGLE) {
        p.error("xml.tag-unterminated");
    }
    m.complete(p, END_TAG);
}
