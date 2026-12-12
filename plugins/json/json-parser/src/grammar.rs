//! The JSON grammar: one value, objects and arrays read item by item up to their own closing
//! bracket.

use devforge_json_syntax::kinds::{
    ARRAY, COLON, COMMA, L_BRACK, L_CURLY, LITERAL, MEMBER, MEMBER_NAME, NUMBER, OBJECT, R_BRACK,
    R_CURLY, STRING, WORD,
};
use devforge_parser_kit::Parser;
use devforge_syntax::SyntaxKind;

pub(crate) fn file(p: &mut Parser<'_>) {
    if !p.at_end() {
        value(p);
    }
    if !p.at_end() {
        let m = p.start();
        p.error("json.end-expected");
        while !p.at_end() {
            p.bump_any();
        }
        m.complete(p, SyntaxKind::ERROR);
    }
}

/// Whether a bare word is one JSON knows. Words the lexer already found wrong (a stray
/// character) are not reported again.
fn check_word(p: &mut Parser<'_>) {
    let text = p.nth_text(0);
    let word_like = text
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$');
    if word_like && !matches!(text, "true" | "false" | "null") {
        p.error("json.unknown-word");
    }
}

fn value(p: &mut Parser<'_>) {
    if p.nested(value_here).is_none() {
        let m = p.start();
        p.error("json.too-deep");
        p.bump_any();
        m.complete(p, SyntaxKind::ERROR);
    }
}

fn value_here(p: &mut Parser<'_>) {
    match p.current() {
        L_CURLY => object(p),
        L_BRACK => array(p),
        STRING | NUMBER | WORD => {
            let m = p.start();
            if p.at(WORD) {
                check_word(p);
            }
            p.bump_any();
            m.complete(p, LITERAL);
        }
        // What closes or separates is left to the collection around.
        R_CURLY | R_BRACK | COMMA | SyntaxKind::EOF => p.error("json.value-expected"),
        _ => {
            let m = p.start();
            p.error("json.value-expected");
            p.bump_any();
            m.complete(p, SyntaxKind::ERROR);
        }
    }
}

fn object(p: &mut Parser<'_>) {
    let m = p.start();
    let group = p.open(L_CURLY);
    let mut first = true;
    while !p.at_close(&group) {
        if !first {
            if !p.eat(COMMA) {
                p.error("json.comma-expected");
            }
            if p.at_close(&group) {
                break;
            }
        }
        first = false;
        if p.at(COMMA) {
            p.error("json.property-expected");
            continue;
        }
        member(p);
    }
    p.close(group, R_CURLY);
    m.complete(p, OBJECT);
}

fn member(p: &mut Parser<'_>) {
    let m = p.start();
    match p.current() {
        STRING => {
            let name = p.start();
            p.bump(STRING);
            name.complete(p, MEMBER_NAME);
        }
        WORD | NUMBER => {
            let name = p.start();
            p.error("json.key-not-string");
            p.bump_any();
            name.complete(p, MEMBER_NAME);
        }
        COLON => p.error("json.property-expected"),
        _ => {
            // Not a property: a value where a key belongs, read so that the parse goes on.
            p.error("json.property-expected");
            if !matches!(p.current(), R_CURLY | R_BRACK) {
                value(p);
            } else {
                let e = p.start();
                p.bump_any();
                e.complete(p, SyntaxKind::ERROR);
            }
            m.complete(p, SyntaxKind::ERROR);
            return;
        }
    }
    if p.eat(COLON) {
        value(p);
    } else {
        p.error("json.colon-expected");
        // `"a" 1`: the value is there all the same.
        if matches!(p.current(), STRING | NUMBER | WORD | L_CURLY | L_BRACK) && !p.nth_at(1, COLON)
        {
            value(p);
        }
    }
    m.complete(p, MEMBER);
}

fn array(p: &mut Parser<'_>) {
    let m = p.start();
    let group = p.open(L_BRACK);
    let mut first = true;
    while !p.at_close(&group) {
        if !first {
            if !p.eat(COMMA) {
                p.error("json.comma-expected");
            }
            if p.at_close(&group) {
                break;
            }
        }
        first = false;
        if p.at(COMMA) {
            p.error("json.value-expected");
            continue;
        }
        if matches!(p.current(), R_CURLY | R_BRACK) {
            // A closing bracket of another kind: not this array's.
            let e = p.start();
            p.error("json.unexpected-bracket");
            p.bump_any();
            e.complete(p, SyntaxKind::ERROR);
            continue;
        }
        value(p);
    }
    p.close(group, R_BRACK);
    m.complete(p, ARRAY);
}
