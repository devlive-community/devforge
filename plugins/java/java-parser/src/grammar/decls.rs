//! Declarations: classes, interfaces, enums, records, annotation types, and their members.

use devforge_java_syntax::kinds::*;
use devforge_parser_kit::{CompletedMarker, Marker, Parser, TokenSet};
use devforge_syntax::SyntaxKind;

use super::anchors::{at_brace_end, at_stray_statement, member_shape, unpaired_close_ahead};
use super::exprs::{arguments, element_value, variable_init};
use super::stmts::statement;
use super::types::{PRIMITIVES, at_type, trailing_dims, type_, type_params, types_joined, varargs};
use super::{MODIFIER_KEYWORDS, at_annotation, at_word, block, modifiers, name, too_deep};

/// Tokens a member always starts with and the member grammar always consumes: where a class
/// body goes on after an error.
const MEMBER_RECOVERY: TokenSet = MODIFIER_KEYWORDS.union(PRIMITIVES).union(TokenSet::new(&[
    CLASS_KW,
    INTERFACE_KW,
    ENUM_KW,
    AT,
    SEMICOLON,
    L_CURLY,
]));

/// True at `record Name(` or `record Name<`.
fn at_record(p: &Parser<'_>) -> bool {
    at_word(p, "record") && p.nth_at(1, IDENT) && (p.nth_at(2, L_PAREN) || p.nth_at(2, L_ANGLE))
}

/// True where a type declaration starts, after its modifiers.
pub(crate) fn at_type_decl(p: &Parser<'_>) -> bool {
    p.at(CLASS_KW)
        || p.at(INTERFACE_KW)
        || p.at(ENUM_KW)
        || (p.at(AT) && p.nth_at(1, INTERFACE_KW))
        || at_record(p)
}

/// What follows modifiers (started at `m`) when it is a declaration: a type or a member. The
/// marker comes back when nothing here declares anything.
pub(crate) fn declaration(p: &mut Parser<'_>, m: Marker) -> Result<CompletedMarker, Marker> {
    if at_type_decl(p) {
        return Ok(type_decl(p, m));
    }
    if p.at(L_ANGLE) {
        type_params(p);
        if p.at(IDENT) && p.nth_at(1, L_PAREN) {
            return Ok(constructor(p, m));
        }
        return Ok(method_or_field(p, m));
    }
    if p.at(IDENT) && p.nth_at(1, L_PAREN) {
        return Ok(constructor(p, m));
    }
    if p.at(IDENT) && p.nth_at(1, L_CURLY) {
        name(p);
        block(p);
        return Ok(m.complete(p, COMPACT_CONSTRUCTOR_DECL));
    }
    if at_type(p) {
        return Ok(method_or_field(p, m));
    }
    Err(m)
}

fn type_decl(p: &mut Parser<'_>, m: Marker) -> CompletedMarker {
    if p.eat(CLASS_KW) {
        name(p);
        if p.at(L_ANGLE) {
            type_params(p);
        }
        clause(p, EXTENDS_KW, EXTENDS_CLAUSE);
        clause(p, IMPLEMENTS_KW, IMPLEMENTS_CLAUSE);
        permits(p);
        class_body(p);
        m.complete(p, CLASS_DECL)
    } else if p.eat(INTERFACE_KW) {
        name(p);
        if p.at(L_ANGLE) {
            type_params(p);
        }
        clause(p, EXTENDS_KW, EXTENDS_CLAUSE);
        permits(p);
        class_body(p);
        m.complete(p, INTERFACE_DECL)
    } else if p.eat(ENUM_KW) {
        name(p);
        clause(p, IMPLEMENTS_KW, IMPLEMENTS_CLAUSE);
        enum_body(p);
        m.complete(p, ENUM_DECL)
    } else if p.eat(AT) {
        p.bump(INTERFACE_KW);
        name(p);
        class_body(p);
        m.complete(p, ANNOTATION_TYPE_DECL)
    } else {
        p.bump_as(RECORD_KW);
        name(p);
        if p.at(L_ANGLE) {
            type_params(p);
        }
        record_header(p);
        clause(p, IMPLEMENTS_KW, IMPLEMENTS_CLAUSE);
        class_body(p);
        m.complete(p, RECORD_DECL)
    }
}

/// `extends A, B` or `implements A, B`, when there.
fn clause(p: &mut Parser<'_>, keyword: SyntaxKind, kind: SyntaxKind) {
    if !p.at(keyword) {
        return;
    }
    let m = p.start();
    p.bump(keyword);
    types_joined(p, COMMA);
    m.complete(p, kind);
}

fn permits(p: &mut Parser<'_>) {
    if !at_word(p, "permits") {
        return;
    }
    let m = p.start();
    p.bump_as(PERMITS_KW);
    types_joined(p, COMMA);
    m.complete(p, PERMITS_CLAUSE);
}

/// `{ members }`
pub(crate) fn class_body(p: &mut Parser<'_>) {
    let m = p.start();
    if p.at(L_CURLY) {
        class_body_contents(p);
    } else {
        p.expect(L_CURLY);
    }
    m.complete(p, CLASS_BODY);
}

/// A class body's braces and members, inside its node: also how it is parsed again.
pub(crate) fn class_body_contents(p: &mut Parser<'_>) {
    let body = p.open(L_CURLY);
    while !at_brace_end(p, &body) {
        member(p);
    }
    if body.is_paired() && p.at(R_CURLY) && member_shape(p, 1).is_some() && unpaired_close_ahead(p)
    {
        // A `}` too many inside: members go on after it, up to the brace it took.
        let stray = p.start();
        p.error("java.parse.unexpected-close");
        p.close(body, R_CURLY);
        stray.complete(p, SyntaxKind::ERROR);
        while !p.at_end() && !(p.at(R_CURLY) && !p.nth_paired(0)) {
            member(p);
        }
        p.expect(R_CURLY);
    } else {
        p.close(body, R_CURLY);
    }
}

/// One member of a class body.
pub(crate) fn member(p: &mut Parser<'_>) {
    if p.nested(member_here).is_none() {
        too_deep(p);
    }
}

fn member_here(p: &mut Parser<'_>) {
    if p.at(SEMICOLON) {
        let m = p.start();
        p.bump(SEMICOLON);
        m.complete(p, EMPTY_DECL);
        return;
    }
    if p.at(L_CURLY) || (p.at(STATIC_KW) && p.nth_at(1, L_CURLY)) {
        let m = p.start();
        p.eat(STATIC_KW);
        block(p);
        m.complete(p, INITIALIZER_BLOCK);
        return;
    }
    if at_stray_statement(p) {
        stray_statement(p);
        return;
    }
    let m = p.start();
    let had_modifiers = modifiers(p).is_some();
    if let Err(m) = declaration(p, m) {
        if had_modifiers {
            p.error("java.parse.expected-member");
            m.complete(p, SyntaxKind::ERROR);
        } else {
            m.abandon(p);
            p.err_recover("java.parse.expected-member", MEMBER_RECOVERY);
        }
    }
}

/// A statement where only declarations go: kept whole, as one error.
pub(crate) fn stray_statement(p: &mut Parser<'_>) {
    let m = p.start();
    p.error("java.parse.statement-outside-method");
    statement(p);
    m.complete(p, SyntaxKind::ERROR);
}

fn constructor(p: &mut Parser<'_>, m: Marker) -> CompletedMarker {
    name(p);
    param_list(p);
    throws(p);
    block(p);
    m.complete(p, CONSTRUCTOR_DECL)
}

/// After modifiers and type parameters: `Type name(...)` or `Type a = 1, b;`.
fn method_or_field(p: &mut Parser<'_>, m: Marker) -> CompletedMarker {
    if type_(p).is_none() {
        p.error("java.parse.expected-type");
    }
    let Some(first) = name(p) else {
        // `Type` and nothing more: as a field, it is missing its name.
        p.expect(SEMICOLON);
        return m.complete(p, FIELD_DECL);
    };
    if p.at(L_PAREN) {
        param_list(p);
        trailing_dims(p);
        throws(p);
        if p.at(DEFAULT_KW) {
            let value = p.start();
            p.bump(DEFAULT_KW);
            element_value(p);
            value.complete(p, DEFAULT_VALUE);
        }
        if p.at(L_CURLY) {
            block(p);
        } else {
            p.expect(SEMICOLON);
        }
        return m.complete(p, METHOD_DECL);
    }
    let declarator = first.precede(p);
    declarator_rest(p, declarator);
    while p.eat(COMMA) {
        let declarator = p.start();
        name(p);
        declarator_rest(p, declarator);
    }
    p.expect(SEMICOLON);
    m.complete(p, FIELD_DECL)
}

/// `[] = value` after a declared name.
pub(crate) fn declarator_rest(p: &mut Parser<'_>, m: Marker) {
    trailing_dims(p);
    if p.eat(EQ) {
        variable_init(p);
    }
    m.complete(p, VARIABLE_DECLARATOR);
}

fn throws(p: &mut Parser<'_>) {
    if !p.at(THROWS_KW) {
        return;
    }
    let m = p.start();
    p.bump(THROWS_KW);
    types_joined(p, COMMA);
    m.complete(p, THROWS_CLAUSE);
}

fn at_param(p: &Parser<'_>) -> bool {
    at_type(p) || p.at(FINAL_KW)
}

/// `(int a, String... rest)`
pub(crate) fn param_list(p: &mut Parser<'_>) {
    let m = p.start();
    if !p.at(L_PAREN) {
        p.expect(L_PAREN);
        m.complete(p, PARAM_LIST);
        return;
    }
    let list = p.open(L_PAREN);
    while !p.at_close(&list) {
        if at_param(p) {
            param(p);
        } else {
            p.err_recover("java.parse.expected-parameter", TokenSet::new(&[COMMA]));
        }
        if !p.at_close(&list) && !p.eat(COMMA) && !at_param(p) {
            p.expect(COMMA);
        }
    }
    p.close(list, R_PAREN);
    m.complete(p, PARAM_LIST);
}

fn param(p: &mut Parser<'_>) {
    let m = p.start();
    modifiers(p);
    type_(p);
    // The receiver: `Outer this` or `Outer Inner.this`.
    if p.at(THIS_KW) || (p.at(IDENT) && p.nth_at(1, DOT) && p.nth_at(2, THIS_KW)) {
        if p.at(IDENT) {
            name(p);
            p.bump(DOT);
        }
        p.bump(THIS_KW);
        m.complete(p, RECEIVER_PARAM);
        return;
    }
    varargs(p);
    name(p);
    trailing_dims(p);
    m.complete(p, PARAM);
}

pub(crate) fn enum_body(p: &mut Parser<'_>) {
    let m = p.start();
    if p.at(L_CURLY) {
        enum_body_contents(p);
    } else {
        p.expect(L_CURLY);
    }
    m.complete(p, ENUM_BODY);
}

/// An enum body's braces, constants and members, inside its node: also how it is parsed again.
pub(crate) fn enum_body_contents(p: &mut Parser<'_>) {
    let body = p.open(L_CURLY);
    while !at_brace_end(p, &body) && !p.at(SEMICOLON) {
        if p.at(IDENT) || at_annotation(p) {
            enum_constant(p);
        } else {
            p.err_recover(
                "java.parse.expected-enum-constant",
                TokenSet::new(&[COMMA, SEMICOLON]),
            );
        }
        if !p.eat(COMMA) && !p.at(SEMICOLON) && !at_brace_end(p, &body) {
            // Something that is not a constant: the members, with their `;` missing.
            p.expect(SEMICOLON);
            break;
        }
    }
    p.eat(SEMICOLON);
    while !at_brace_end(p, &body) {
        member(p);
    }
    p.close(body, R_CURLY);
}

fn enum_constant(p: &mut Parser<'_>) {
    let m = p.start();
    modifiers(p);
    name(p);
    if p.at(L_PAREN) {
        arguments(p);
    }
    if p.at(L_CURLY) {
        class_body(p);
    }
    m.complete(p, ENUM_CONSTANT);
}

fn record_header(p: &mut Parser<'_>) {
    let m = p.start();
    if !p.at(L_PAREN) {
        p.expect(L_PAREN);
        m.complete(p, RECORD_HEADER);
        return;
    }
    let list = p.open(L_PAREN);
    while !p.at_close(&list) {
        if at_param(p) {
            let component = p.start();
            modifiers(p);
            type_(p);
            varargs(p);
            name(p);
            component.complete(p, RECORD_COMPONENT);
        } else {
            p.err_recover("java.parse.expected-parameter", TokenSet::new(&[COMMA]));
        }
        if !p.at_close(&list) && !p.eat(COMMA) && !at_param(p) {
            p.expect(COMMA);
        }
    }
    p.close(list, R_PAREN);
    m.complete(p, RECORD_HEADER);
}

#[cfg(test)]
#[path = "decls_test.rs"]
mod tests;
