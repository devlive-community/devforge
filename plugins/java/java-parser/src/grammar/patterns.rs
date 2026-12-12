//! Patterns: `String s`, `final var x`, `Point(int x, Point(var a, _))`, `_`.

use devforge_java_syntax::kinds::*;
use devforge_parser_kit::Parser;

use super::types::type_;
use super::{at_annotation, finish_group, modifiers, name, too_deep};

/// True where a pattern starts, rather than a type (after `instanceof`) or a constant (in a
/// `case`): modifiers, `_`, or a type followed by a name or by `(`.
pub(crate) fn at_pattern(p: &mut Parser<'_>) -> bool {
    if p.at(FINAL_KW) || at_annotation(p) || at_underscore(p) {
        return true;
    }
    let mut found = false;
    p.speculate(|p| {
        if type_(p).is_some() {
            // `when` after a type starts a guard, unless what follows ends the pattern:
            // then it is a variable named `when`.
            let named = p.at(IDENT)
                && (p.nth_text(0) != "when"
                    || p.nth_at(1, ARROW)
                    || p.nth_at(1, COLON)
                    || p.nth_at(1, COMMA)
                    || p.nth_at(1, R_PAREN));
            found = named || p.at(L_PAREN);
        }
        None::<()>
    });
    found
}

/// True at `_` alone: the unnamed pattern.
fn at_underscore(p: &Parser<'_>) -> bool {
    p.at(IDENT) && p.nth_text(0) == "_" && !p.nth_at(1, DOT) && !p.nth_at(1, L_PAREN)
}

/// A type pattern or a record pattern.
pub(crate) fn pattern(p: &mut Parser<'_>) {
    if p.nested(pattern_here).is_none() {
        too_deep(p);
    }
}

fn pattern_here(p: &mut Parser<'_>) {
    let m = p.start();
    if at_underscore(p) {
        name(p);
        m.complete(p, TYPE_PATTERN);
        return;
    }
    modifiers(p);
    if type_(p).is_none() {
        p.error("java.parse.expected-type");
    }
    if p.at(L_PAREN) {
        let list = p.open(L_PAREN);
        while !p.at_close(&list) {
            if at_pattern(p) {
                pattern(p);
            } else {
                break;
            }
            if !p.at_close(&list) && !p.eat(COMMA) {
                break;
            }
        }
        finish_group(p, list, R_PAREN);
        m.complete(p, RECORD_PATTERN);
        return;
    }
    name(p);
    m.complete(p, TYPE_PATTERN);
}

#[cfg(test)]
#[path = "patterns_test.rs"]
mod tests;
