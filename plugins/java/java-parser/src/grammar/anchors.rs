//! Where recovery takes hold again: lookaheads that recognize members, statements and
//! braces out of place, without consuming anything.

use devforge_java_syntax::kinds::*;
use devforge_parser_kit::{Delimited, Parser};

use super::MODIFIER_KEYWORDS;
use super::types::PRIMITIVES;

/// What the tokens ahead read as, when they start a method or a field.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum MemberShape {
    /// `Type name (`: a method, which no block may hold.
    Method,
    /// `Type name =`, `Type name;` or `Type name,`: a field, or a local variable.
    Field,
}

/// Reads ahead from `n` over modifiers, annotations and type parameters, then a type and a
/// name: does a method or a field start there?
pub(crate) fn member_shape(p: &Parser<'_>, mut n: usize) -> Option<MemberShape> {
    loop {
        if MODIFIER_KEYWORDS.contains(p.nth(n)) {
            n += 1;
        } else if p.nth_at(n, AT) && p.nth_at(n + 1, IDENT) {
            n += 2;
            while p.nth_at(n, DOT) && p.nth_at(n + 1, IDENT) {
                n += 2;
            }
            if p.nth_at(n, L_PAREN) {
                n += p.partner(n)? + 1;
            }
        } else {
            break;
        }
    }
    if p.nth_at(n, L_ANGLE) {
        n = skip_angles(p, n)?;
    }
    if !p.nth_at(n, IDENT) && !PRIMITIVES.contains(p.nth(n)) {
        return None;
    }
    // `yield f(x)` yields, as no type is named `yield`.
    if p.nth_text(n) == "yield" {
        return None;
    }
    // `record R(` declares a record, not a method returning `record`.
    if p.nth_text(n) == "record"
        && p.nth_at(n + 1, IDENT)
        && (p.nth_at(n + 2, L_PAREN) || p.nth_at(n + 2, L_ANGLE))
    {
        return None;
    }
    n += 1;
    loop {
        match p.nth(n) {
            DOT if p.nth_at(n + 1, IDENT) => n += 2,
            L_ANGLE => n = skip_angles(p, n)?,
            L_BRACK if p.nth_at(n + 1, R_BRACK) => n += 2,
            _ => break,
        }
    }
    if !p.nth_at(n, IDENT) {
        return None;
    }
    match p.nth(n + 1) {
        L_PAREN => Some(MemberShape::Method),
        EQ | SEMICOLON | COMMA => Some(MemberShape::Field),
        _ => None,
    }
}

/// Past the `<...>` that starts `n` places ahead, when it can be type arguments.
fn skip_angles(p: &Parser<'_>, mut n: usize) -> Option<usize> {
    let mut depth = 0usize;
    loop {
        let kind = p.nth(n);
        match kind {
            L_ANGLE => depth += 1,
            R_ANGLE => {
                depth -= 1;
                if depth == 0 {
                    return Some(n + 1);
                }
            }
            IDENT | DOT | COMMA | QUESTION | EXTENDS_KW | SUPER_KW | AMP | L_BRACK | R_BRACK
            | AT => {}
            _ if PRIMITIVES.contains(kind) => {}
            _ => return None,
        }
        n += 1;
    }
}

/// True where a block meets what only a class body holds, so that the block must have been
/// left open: a method header, or an access modifier before a member.
pub(crate) fn at_member_in_block(p: &Parser<'_>) -> bool {
    match member_shape(p, 0) {
        Some(MemberShape::Method) => true,
        Some(MemberShape::Field) => p.at(PUBLIC_KW) || p.at(PROTECTED_KW) || p.at(PRIVATE_KW),
        None => false,
    }
}

/// True where a class body or a file meets a statement, which only a method may hold.
pub(crate) fn at_stray_statement(p: &Parser<'_>) -> bool {
    match p.current() {
        IF_KW | FOR_KW | WHILE_KW | DO_KW | RETURN_KW | THROW_KW | TRY_KW | SWITCH_KW
        | BREAK_KW | CONTINUE_KW | ASSERT_KW | THIS_KW | SUPER_KW | PLUS2 | MINUS2 => true,
        SYNCHRONIZED_KW => p.nth_at(1, L_PAREN),
        IDENT => {
            let mut n = 0;
            while p.nth_at(n + 1, DOT) && p.nth_at(n + 2, IDENT) {
                n += 2;
            }
            match p.nth(n + 1) {
                EQ | PLUS_EQ | MINUS_EQ | STAR_EQ | SLASH_EQ | PERCENT_EQ | AMP_EQ | PIPE_EQ
                | CARET_EQ | SHL_EQ | PLUS2 | MINUS2 => true,
                // `a.b(...)` is a call; `Name(...)` a constructor when a body follows.
                L_PAREN if n > 0 => true,
                L_PAREN => p.partner(n + 1).is_some_and(|close| {
                    let after = n + 1 + close + 1;
                    !p.nth_at(after, L_CURLY) && !p.nth_at(after, THROWS_KW)
                }),
                _ => false,
            }
        }
        _ => false,
    }
}

/// True when a `}` ahead, past the current token and inside the same group, ends no group:
/// the partner of a brace that a stray `}` before it took.
pub(crate) fn unpaired_close_ahead(p: &Parser<'_>) -> bool {
    let mut n = 1;
    loop {
        match p.nth(n) {
            R_CURLY if !p.nth_paired(n) => return true,
            // Groups inside are skipped whole: a paired closing bracket ends the group around,
            // and the search with it, so that it looks at nothing outside.
            R_CURLY | R_PAREN | R_BRACK => return false,
            k if k == devforge_syntax::SyntaxKind::EOF => return false,
            _ => n += p.partner(n).unwrap_or(0) + 1,
        }
    }
}

/// True where the brace group `body` ends: at its closing brace or, when nothing closes it,
/// at any `}`, which then belongs to the group around it or to nothing.
pub(crate) fn at_brace_end(p: &Parser<'_>, body: &Delimited) -> bool {
    p.at_close(body) || (!body.is_paired() && p.at(R_CURLY))
}

#[cfg(test)]
#[path = "anchors_test.rs"]
mod tests;
