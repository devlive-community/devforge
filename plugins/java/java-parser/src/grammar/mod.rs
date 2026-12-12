//! Java's grammar, as recursive descent over the parser kit.

mod decls;
mod items;
mod stmts;
mod types;

use devforge_java_syntax::kinds::*;
use devforge_parser_kit::{CompletedMarker, Parser, TokenSet};

pub(crate) use items::source_file;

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
fn annotation(p: &mut Parser<'_>) -> CompletedMarker {
    let m = p.start();
    p.bump(AT);
    qualified_name(p);
    if p.at(L_PAREN) {
        annotation_args(p);
    }
    m.complete(p, ANNOTATION)
}

/// The arguments of an annotation. Until expressions are parsed, their tokens are kept as
/// they are.
fn annotation_args(p: &mut Parser<'_>) {
    let m = p.start();
    let args = p.open(L_PAREN);
    while !p.at_close(&args) {
        p.bump_any();
    }
    p.close(args, R_PAREN);
    m.complete(p, ANNOTATION_ARGS);
}

/// Tokens up to the next `,` or `;`, a closing bracket, or a `:` no `?` waits for, where an
/// expression goes until expressions are parsed. Bracketed groups are taken whole.
fn expression_tokens(p: &mut Parser<'_>) {
    let mut questions = 0usize;
    loop {
        let kind = p.current();
        if p.at_end()
            || [COMMA, SEMICOLON, R_PAREN, R_CURLY, R_BRACK].contains(&kind)
            || (kind == COLON && questions == 0)
        {
            return;
        }
        if kind == QUESTION {
            questions += 1;
        } else if kind == COLON {
            questions -= 1;
        }
        match p.partner(0) {
            Some(distance) => {
                for _ in 0..=distance {
                    p.bump_any();
                }
            }
            None => p.bump_any(),
        }
    }
}

/// A block between braces.
fn block(p: &mut Parser<'_>) {
    stmts::block(p);
}

/// `(a, b)` after a call. Until expressions are parsed, its tokens are kept as they are.
fn arguments(p: &mut Parser<'_>) {
    let m = p.start();
    let args = p.open(L_PAREN);
    while !p.at_close(&args) {
        p.bump_any();
    }
    p.close(args, R_PAREN);
    m.complete(p, ARGUMENTS);
}
