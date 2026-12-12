//! Java's grammar, as recursive descent over the parser kit.

mod anchors;
mod decls;
mod exprs;
mod items;
mod patterns;
mod stmts;
mod types;

use devforge_java_syntax::kinds::*;
use devforge_parser_kit::{CompletedMarker, Delimited, Parser, TokenSet};
use devforge_syntax::SyntaxKind;

pub(crate) use decls::{class_body_contents, enum_body_contents};
pub(crate) use items::source_file;
pub(crate) use stmts::{block_contents, switch_block_contents};

/// True at the name `word`, which acts as a keyword here.
fn at_word(p: &Parser<'_>, word: &str) -> bool {
    p.at(IDENT) && p.nth_text(0) == word
}

/// True when the token `n` places ahead is the name `word`.
fn nth_word(p: &Parser<'_>, n: usize, word: &str) -> bool {
    p.nth_at(n, IDENT) && p.nth_text(n) == word
}

/// Consumes the name `word` as the keyword `kind`, or reports `kind` missing.
fn expect_word(p: &mut Parser<'_>, word: &str, kind: devforge_syntax::SyntaxKind) -> bool {
    if at_word(p, word) {
        p.bump_as(kind);
        true
    } else {
        p.expect(kind)
    }
}

/// True at `non-sealed`, written without spaces.
fn at_non_sealed(p: &Parser<'_>) -> bool {
    at_word(p, "non")
        && p.nth_joined(0)
        && p.nth_at(1, MINUS)
        && p.nth_joined(1)
        && nth_word(p, 2, "sealed")
}

/// A name, or an error where one is missing.
fn name(p: &mut Parser<'_>) -> Option<CompletedMarker> {
    if !p.at(IDENT) {
        p.expect(IDENT);
        return None;
    }
    let m = p.start();
    p.bump(IDENT);
    Some(m.complete(p, NAME))
}

/// `a.b.c`, stopping before `.*`.
fn qualified_name(p: &mut Parser<'_>) -> CompletedMarker {
    let m = p.start();
    name(p);
    while p.at(DOT) && !p.nth_at(1, STAR) {
        p.bump(DOT);
        name(p);
    }
    m.complete(p, QUALIFIED_NAME)
}

/// Keywords that are always modifiers.
const MODIFIER_KEYWORDS: TokenSet = TokenSet::new(&[
    PUBLIC_KW,
    PROTECTED_KW,
    PRIVATE_KW,
    STATIC_KW,
    ABSTRACT_KW,
    FINAL_KW,
    NATIVE_KW,
    SYNCHRONIZED_KW,
    TRANSIENT_KW,
    VOLATILE_KW,
    STRICTFP_KW,
    DEFAULT_KW,
]);

/// True where `sealed` or `non-sealed` acts as a modifier: before more of a declaration.
fn at_sealed_modifier(p: &Parser<'_>) -> bool {
    let after = if at_word(p, "sealed") {
        1
    } else if at_non_sealed(p) {
        3
    } else {
        return false;
    };
    let next = p.nth(after);
    MODIFIER_KEYWORDS.contains(next)
        || next == CLASS_KW
        || next == INTERFACE_KW
        || next == AT
        || ["sealed", "non", "record"]
            .iter()
            .any(|word| nth_word(p, after, word))
}

/// True at an annotation, which `@interface` is not.
fn at_annotation(p: &Parser<'_>) -> bool {
    p.at(AT) && !p.nth_at(1, INTERFACE_KW)
}

fn at_modifier(p: &Parser<'_>) -> bool {
    p.at_set(MODIFIER_KEYWORDS) || at_annotation(p) || at_sealed_modifier(p)
}

/// Modifiers and annotations, when there are any.
fn modifiers(p: &mut Parser<'_>) -> Option<CompletedMarker> {
    if !at_modifier(p) {
        return None;
    }
    let m = p.start();
    while at_modifier(p) {
        if at_annotation(p) {
            annotation(p);
        } else if at_word(p, "sealed") {
            p.bump_as(SEALED_KW);
        } else if at_non_sealed(p) {
            p.bump_joined(NON_SEALED_KW, 3);
        } else {
            p.bump_any();
        }
    }
    Some(m.complete(p, MODIFIERS))
}

/// `@Name` or `@Name(...)`.
/// Past the nesting limit: reports it and takes the current token as one error, so that the
/// grammar still moves on however deep the input goes.
fn too_deep(p: &mut Parser<'_>) -> CompletedMarker {
    let m = p.start();
    p.error("java.parse.too-deep");
    p.bump_any();
    m.complete(p, SyntaxKind::ERROR)
}

fn annotation(p: &mut Parser<'_>) -> CompletedMarker {
    p.nested(annotation_here).unwrap_or_else(|| too_deep(p))
}

fn annotation_here(p: &mut Parser<'_>) -> CompletedMarker {
    let m = p.start();
    p.bump(AT);
    qualified_name(p);
    if p.at(L_PAREN) {
        annotation_args(p);
    }
    m.complete(p, ANNOTATION)
}

/// `(value)` or `(name = value, other = {a, b})`.
fn annotation_args(p: &mut Parser<'_>) {
    let m = p.start();
    let args = p.open(L_PAREN);
    while !p.at_close(&args) {
        let arg = p.start();
        if p.at(IDENT) && p.nth_at(1, EQ) {
            name(p);
            p.bump(EQ);
        }
        exprs::element_value(p);
        arg.complete(p, ANNOTATION_ARG);
        if !p.at_close(&args) && !p.eat(COMMA) {
            break;
        }
    }
    finish_group(p, args, R_PAREN);
    m.complete(p, ANNOTATION_ARGS);
}

/// A block between braces.
fn block(p: &mut Parser<'_>) {
    stmts::block(p);
}

/// Ends a bracketed group: what is left before its closing bracket becomes one error, then
/// the bracket is consumed or reported missing. An unpaired group skips nothing, so that it
/// cannot swallow the rest of the file.
fn finish_group(p: &mut Parser<'_>, group: Delimited, kind: SyntaxKind) {
    if group.is_paired() && !p.at_close(&group) {
        let m = p.start();
        p.error("java.parse.unexpected");
        while !p.at_close(&group) {
            p.bump_any();
        }
        m.complete(p, SyntaxKind::ERROR);
    }
    p.close(group, kind);
}
