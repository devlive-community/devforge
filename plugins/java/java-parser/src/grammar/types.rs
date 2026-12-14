//! Types as they are used: `int`, `Map<K, List<V>>`, `Outer.Inner`, `String[]`, `? extends T`.

use devforge_java_syntax::kinds::*;
use devforge_parser_kit::{CompletedMarker, Parser, TokenSet};

use super::{annotation, at_annotation, modifiers, name, too_deep};

/// `boolean`, `int`, … and `void`.
pub(crate) const PRIMITIVES: TokenSet = TokenSet::new(&[
    BOOLEAN_KW, BYTE_KW, SHORT_KW, INT_KW, LONG_KW, CHAR_KW, FLOAT_KW, DOUBLE_KW, VOID_KW,
]);

/// True where a type can start.
pub(crate) fn at_type(p: &Parser<'_>) -> bool {
    p.at(IDENT) || p.at_set(PRIMITIVES) || at_annotation(p)
}

/// Annotations written on a type.
fn type_annotations(p: &mut Parser<'_>) {
    while at_annotation(p) {
        annotation(p);
    }
}

/// A type, with its array dimensions. Nothing is consumed where no type starts.
pub(crate) fn type_(p: &mut Parser<'_>) -> Option<CompletedMarker> {
    let base = non_array_type(p)?;
    Some(dims(p, base))
}

/// A type without array dimensions.
pub(crate) fn non_array_type(p: &mut Parser<'_>) -> Option<CompletedMarker> {
    if !at_type(p) {
        return None;
    }
    p.nested(non_array_type_here).or_else(|| Some(too_deep(p)))
}

fn non_array_type_here(p: &mut Parser<'_>) -> CompletedMarker {
    let m = p.start();
    type_annotations(p);
    if p.at_set(PRIMITIVES) {
        p.bump_any();
        return m.complete(p, PRIMITIVE_TYPE);
    }
    name(p);
    if p.at(L_ANGLE) {
        type_args(p);
    }
    let mut ty = m.complete(p, CLASS_TYPE);
    // `Outer<A>.Inner`, `java.util.@Nullable List`
    while p.at(DOT) && (p.nth_at(1, IDENT) || p.nth_at(1, AT)) {
        let m = ty.precede(p);
        p.bump(DOT);
        type_annotations(p);
        name(p);
        if p.at(L_ANGLE) {
            type_args(p);
        }
        ty = m.complete(p, CLASS_TYPE);
    }
    ty
}

/// How many tokens the annotations here take (`@A @b.C(x = 1)`); none when one of them does
/// not end.
fn annotations_len(p: &Parser<'_>) -> Option<usize> {
    let mut n = 0;
    while p.nth_at(n, AT) && !p.nth_at(n + 1, INTERFACE_KW) {
        n += 1;
        while p.nth_at(n, IDENT) && p.nth_at(n + 1, DOT) {
            n += 2;
        }
        n += 1;
        if p.nth_at(n, L_PAREN) {
            n += p.partner(n)? + 1;
        }
    }
    Some(n)
}

/// True at `[]`, possibly annotated: `@Nullable []`.
pub(crate) fn at_dim(p: &Parser<'_>) -> bool {
    annotations_len(p).is_some_and(|n| p.nth_at(n, L_BRACK) && p.nth_at(n + 1, R_BRACK))
}

/// `...` of a variable arity parameter, with the annotations of the array it makes
/// (`Object @Nullable ... args`), where there is one.
pub(crate) fn varargs(p: &mut Parser<'_>) {
    if annotations_len(p).is_some_and(|n| p.nth_at(n, DOT3)) {
        type_annotations(p);
        p.bump(DOT3);
    }
}

/// `[]` after a type, each wrapping it in an array type.
pub(crate) fn dims(p: &mut Parser<'_>, mut ty: CompletedMarker) -> CompletedMarker {
    while at_dim(p) {
        let m = ty.precede(p);
        dim(p);
        ty = m.complete(p, ARRAY_TYPE);
    }
    ty
}

/// One `[]`.
pub(crate) fn dim(p: &mut Parser<'_>) {
    let m = p.start();
    type_annotations(p);
    p.bump(L_BRACK);
    p.expect(R_BRACK);
    m.complete(p, DIM);
}

/// `[]`s after a name, as in `int x[]`.
pub(crate) fn trailing_dims(p: &mut Parser<'_>) {
    while at_dim(p) {
        dim(p);
    }
}

/// `<A, ? extends B>`, or the diamond `<>`.
pub(crate) fn type_args(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(L_ANGLE);
    if !p.at(R_ANGLE) {
        loop {
            if p.at(QUESTION) || (at_annotation(p) && wildcard_after_annotations(p)) {
                wildcard(p);
            } else if type_(p).is_none() {
                p.error("java.parse.expected-type");
                break;
            }
            if !p.eat(COMMA) {
                break;
            }
        }
    }
    p.expect(R_ANGLE);
    m.complete(p, TYPE_ARGS);
}

/// True when the annotations here are followed by `?`.
fn wildcard_after_annotations(p: &Parser<'_>) -> bool {
    annotations_len(p).is_some_and(|n| p.nth_at(n, QUESTION))
}

fn wildcard(p: &mut Parser<'_>) {
    let m = p.start();
    type_annotations(p);
    p.bump(QUESTION);
    if p.at(EXTENDS_KW) || p.at(SUPER_KW) {
        let bound = p.start();
        p.bump_any();
        if type_(p).is_none() {
            p.error("java.parse.expected-type");
        }
        bound.complete(p, WILDCARD_BOUND);
    }
    m.complete(p, WILDCARD_TYPE);
}

/// `<T extends A & B, U>`
pub(crate) fn type_params(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(L_ANGLE);
    loop {
        let param = p.start();
        modifiers(p);
        name(p);
        if p.at(EXTENDS_KW) {
            let bound = p.start();
            p.bump(EXTENDS_KW);
            types_joined(p, AMP);
            bound.complete(p, TYPE_BOUND);
        }
        param.complete(p, TYPE_PARAM);
        if !p.eat(COMMA) {
            break;
        }
    }
    p.expect(R_ANGLE);
    m.complete(p, TYPE_PARAMS);
}

/// Types joined by `separator`: `A, B` or `A & B`.
pub(crate) fn types_joined(p: &mut Parser<'_>, separator: devforge_syntax::SyntaxKind) {
    loop {
        if type_(p).is_none() {
            p.error("java.parse.expected-type");
            return;
        }
        if !p.eat(separator) {
            return;
        }
    }
}
