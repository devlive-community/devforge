//! Expressions, by precedence climbing.

use devforge_java_syntax::kinds::*;
use devforge_parser_kit::{CompletedMarker, Marker, Parser, TokenSet};
use devforge_syntax::SyntaxKind;

use super::patterns::{at_pattern, pattern};
use super::stmts::{block, switch_block};
use super::types::{PRIMITIVES, at_dim, non_array_type, trailing_dims, type_, type_args, varargs};
use super::{annotation, at_annotation, finish_group, modifiers, name, too_deep};

/// Tokens that are literals.
const LITERALS: TokenSet = TokenSet::new(&[
    INT_LITERAL,
    LONG_LITERAL,
    FLOAT_LITERAL,
    DOUBLE_LITERAL,
    CHAR_LITERAL,
    STRING_LITERAL,
    TEXT_BLOCK,
    TRUE_KW,
    FALSE_KW,
    NULL_KW,
]);

/// What can follow `(Type)` when it is a cast to a reference type: an operand that does not
/// start with `+` or `-`.
const CAST_OPERAND: TokenSet = LITERALS.union(PRIMITIVES).union(TokenSet::new(&[
    IDENT, THIS_KW, SUPER_KW, NEW_KW, SWITCH_KW, L_PAREN, BANG, TILDE,
]));

/// Binding powers, loosest first.
const ASSIGN: u8 = 1;
const CONDITIONAL: u8 = 2;
/// Where a case label's expression starts: tighter than a conditional, so that its `:` and
/// `->` end the label.
pub(crate) const CASE_LABEL: u8 = 3;
const RELATIONAL: u8 = 9;
const UNARY: u8 = 13;

/// An operator here, between two operands: its kind, how many tokens it takes, and how
/// tightly it binds.
fn infix(p: &Parser<'_>) -> Option<(SyntaxKind, usize, u8)> {
    let kind = p.current();
    let found = match kind {
        R_ANGLE => {
            // The lexer leaves `>` alone, so that `List<List<A>>` closes twice.
            if p.at_joined(&[R_ANGLE, R_ANGLE, R_ANGLE, EQ]) {
                (USHR_EQ, 4, ASSIGN)
            } else if p.at_joined(&[R_ANGLE, R_ANGLE, EQ]) {
                (SHR_EQ, 3, ASSIGN)
            } else if p.at_joined(&[R_ANGLE, R_ANGLE, R_ANGLE]) {
                (USHR, 3, 10)
            } else if p.at_joined(&[R_ANGLE, R_ANGLE]) {
                (SHR, 2, 10)
            } else if p.at_joined(&[R_ANGLE, EQ]) {
                (GT_EQ, 2, RELATIONAL)
            } else {
                (R_ANGLE, 1, RELATIONAL)
            }
        }
        EQ | PLUS_EQ | MINUS_EQ | STAR_EQ | SLASH_EQ | PERCENT_EQ | AMP_EQ | PIPE_EQ | CARET_EQ
        | SHL_EQ => (kind, 1, ASSIGN),
        QUESTION => (kind, 1, CONDITIONAL),
        PIPE2 => (kind, 1, 3),
        AMP2 => (kind, 1, 4),
        PIPE => (kind, 1, 5),
        CARET => (kind, 1, 6),
        AMP => (kind, 1, 7),
        EQ2 | NEQ => (kind, 1, 8),
        L_ANGLE | LT_EQ | GT_EQ | INSTANCEOF_KW => (kind, 1, RELATIONAL),
        SHL | SHR | USHR => (kind, 1, 10),
        PLUS | MINUS => (kind, 1, 11),
        STAR | SLASH | PERCENT => (kind, 1, 12),
        _ => return None,
    };
    Some(found)
}

/// True where an expression starts.
pub(crate) fn at_expr(p: &Parser<'_>) -> bool {
    p.at_set(super::stmts::EXPR_START)
}

/// An expression; where none starts, an error and nothing consumed.
pub(crate) fn expr(p: &mut Parser<'_>) -> Option<CompletedMarker> {
    let found = expr_bp(p, ASSIGN);
    if found.is_none() {
        p.error("java.parse.expected-expression");
    }
    found
}

/// An expression whose operators bind at least as tightly as `min`.
///
/// A lambda stands only where an assignment or a conditional could: never as the operand of
/// a tighter operator, so that `case a + b -> ...` holds no lambda.
pub(crate) fn expr_bp(p: &mut Parser<'_>, min: u8) -> Option<CompletedMarker> {
    match p.nested(|p| expr_bp_here(p, min)) {
        Some(found) => found,
        None => at_expr(p).then(|| too_deep(p)),
    }
}

fn expr_bp_here(p: &mut Parser<'_>, min: u8) -> Option<CompletedMarker> {
    if min <= CONDITIONAL && at_lambda(p) {
        return Some(lambda(p));
    }
    let mut lhs = unary(p, min)?;
    while let Some((kind, tokens, power)) = infix(p) {
        if power < min {
            break;
        }
        let m = lhs.precede(p);
        if tokens == 1 {
            p.bump(kind);
        } else {
            p.bump_joined(kind, tokens);
        }
        lhs = match kind {
            QUESTION => {
                expr(p);
                p.expect(COLON);
                // Right to left: `a ? b : c ? d : e`.
                operand(p, CONDITIONAL);
                m.complete(p, CONDITIONAL_EXPR)
            }
            INSTANCEOF_KW => {
                if at_pattern(p) {
                    pattern(p);
                } else if type_(p).is_none() {
                    p.error("java.parse.expected-type");
                }
                m.complete(p, INSTANCEOF_EXPR)
            }
            _ if power == ASSIGN => {
                operand(p, ASSIGN);
                m.complete(p, ASSIGN_EXPR)
            }
            _ => {
                // Left to right: the right side binds tighter.
                operand(p, power + 1);
                m.complete(p, BINARY_EXPR)
            }
        };
    }
    Some(lhs)
}

/// The operand after an operator, reported where it is missing.
fn operand(p: &mut Parser<'_>, min: u8) {
    if expr_bp(p, min).is_none() {
        p.error("java.parse.expected-expression");
    }
}

/// An operand with its prefix operators, in a place where operators bind at least as
/// tightly as `min`.
fn unary(p: &mut Parser<'_>, min: u8) -> Option<CompletedMarker> {
    if p.at(PLUS) || p.at(MINUS) || p.at(BANG) || p.at(TILDE) || p.at(PLUS2) || p.at(MINUS2) {
        let m = p.start();
        p.bump_any();
        operand(p, UNARY);
        return Some(m.complete(p, PREFIX_EXPR));
    }
    if p.at(L_PAREN)
        && let Some(cast) = cast(p, min)
    {
        return Some(cast);
    }
    let primary = primary(p)?;
    Some(postfix(p, primary))
}

/// `(Type) operand` or `(A & B) operand`, when the parentheses here hold a cast.
fn cast(p: &mut Parser<'_>, min: u8) -> Option<CompletedMarker> {
    let primitive = PRIMITIVES.contains(p.nth(1));
    let m = p.speculate(|p| {
        let m = p.start();
        p.bump(L_PAREN);
        let mut typed = type_(p).is_some();
        while typed && p.eat(AMP) {
            typed = type_(p).is_some();
        }
        if !typed || !p.at(R_PAREN) {
            m.abandon(p);
            return None;
        }
        p.bump(R_PAREN);
        // `(int) -x` casts; `(a) - x` subtracts.
        let operand = if primitive {
            at_expr(p)
        } else {
            p.at_set(CAST_OPERAND) || at_lambda(p)
        };
        if operand {
            Some(m)
        } else {
            m.abandon(p);
            None
        }
    })?;
    // `(Runnable) () -> {}`, where a lambda may stand; but `case (int) A -> ...` is a rule.
    if min <= CONDITIONAL && at_lambda(p) {
        lambda(p);
    } else {
        operand(p, UNARY);
    }
    Some(m.complete(p, CAST_EXPR))
}

/// True where a lambda starts: `x ->` or `(...) ->`.
fn at_lambda(p: &Parser<'_>) -> bool {
    (p.at(IDENT) && p.nth_at(1, ARROW))
        || (p.at(L_PAREN) && p.partner(0).is_some_and(|close| p.nth_at(close + 1, ARROW)))
}

fn lambda(p: &mut Parser<'_>) -> CompletedMarker {
    let m = p.start();
    let params = p.start();
    if p.at(IDENT) {
        name(p);
    } else {
        let list = p.open(L_PAREN);
        while !p.at_close(&list) {
            lambda_param(p);
            if !p.at_close(&list) && !p.eat(COMMA) {
                break;
            }
        }
        finish_group(p, list, R_PAREN);
    }
    params.complete(p, LAMBDA_PARAMS);
    p.bump(ARROW);
    if p.at(L_CURLY) {
        block(p);
    } else {
        expr(p);
    }
    m.complete(p, LAMBDA_EXPR)
}

/// `a`, `int a`, `final var a`, `String... rest`.
fn lambda_param(p: &mut Parser<'_>) {
    let m = p.start();
    modifiers(p);
    let bare = p.at(IDENT) && (p.nth_at(1, COMMA) || p.nth_at(1, R_PAREN));
    if !bare && type_(p).is_none() {
        p.err_recover("java.parse.expected-parameter", TokenSet::new(&[COMMA]));
        m.complete(p, LAMBDA_PARAM);
        return;
    }
    varargs(p);
    name(p);
    trailing_dims(p);
    m.complete(p, LAMBDA_PARAM);
}

/// How far [`type_use`] looks for the end of a type.
const TYPE_USE_LOOKAHEAD: usize = 128;

/// What a type is followed by when it is used as an expression.
enum TypeUse {
    /// `int.class`, `String[].class`
    ClassLiteral,
    /// `List<String>::new`, `int[]::clone`
    MethodRef,
}

/// Looks ahead over what reads as a type: is it followed by `.class`, or by `::` when only a
/// type could stand there (with type arguments, array brackets, or a primitive)?
fn type_use(p: &Parser<'_>) -> Option<TypeUse> {
    let mut complex = p.at_set(PRIMITIVES);
    let mut depth = 0usize;
    let mut n = 0;
    loop {
        // No type is this long; a comparison chain `a < b < c ...` is, and must not be read
        // again from each of its operands.
        if n > TYPE_USE_LOOKAHEAD {
            return None;
        }
        let kind = p.nth(n);
        match kind {
            IDENT => {}
            _ if PRIMITIVES.contains(kind) && (n == 0 || depth > 0) => {}
            DOT if depth == 0 && p.nth_at(n + 1, CLASS_KW) => return Some(TypeUse::ClassLiteral),
            DOT => {}
            L_ANGLE => {
                depth += 1;
                complex = true;
            }
            R_ANGLE if depth > 0 => depth -= 1,
            L_BRACK if p.nth_at(n + 1, R_BRACK) => {
                complex = true;
                n += 1;
            }
            COMMA | QUESTION | EXTENDS_KW | SUPER_KW | AMP if depth > 0 => {}
            COLON2 if depth == 0 && complex => return Some(TypeUse::MethodRef),
            _ => return None,
        }
        n += 1;
    }
}

fn primary(p: &mut Parser<'_>) -> Option<CompletedMarker> {
    if p.at(IDENT) || p.at_set(PRIMITIVES) {
        match type_use(p) {
            Some(TypeUse::ClassLiteral) => {
                let m = p.start();
                type_(p);
                p.bump(DOT);
                p.bump(CLASS_KW);
                return Some(m.complete(p, CLASS_LITERAL));
            }
            Some(TypeUse::MethodRef) => {
                let m = p.start();
                type_(p);
                return Some(method_ref_rest(p, m));
            }
            None => {}
        }
    }
    let kind = p.current();
    let m = p.start();
    let done = match kind {
        _ if LITERALS.contains(kind) => {
            p.bump_any();
            m.complete(p, LITERAL)
        }
        IDENT => {
            name(p);
            if p.at(L_PAREN) {
                arguments(p);
                m.complete(p, METHOD_CALL)
            } else {
                m.complete(p, NAME_EXPR)
            }
        }
        THIS_KW | SUPER_KW => {
            p.bump_any();
            if p.at(L_PAREN) {
                arguments(p);
                m.complete(p, CONSTRUCTOR_CALL)
            } else {
                m.complete(
                    p,
                    if kind == THIS_KW {
                        THIS_EXPR
                    } else {
                        SUPER_EXPR
                    },
                )
            }
        }
        L_PAREN => {
            let group = p.open(L_PAREN);
            expr(p);
            finish_group(p, group, R_PAREN);
            m.complete(p, PAREN_EXPR)
        }
        NEW_KW => creation(p, m),
        SWITCH_KW => {
            p.bump(SWITCH_KW);
            paren_expr(p);
            switch_block(p);
            m.complete(p, SWITCH_EXPR)
        }
        _ if PRIMITIVES.contains(kind) => {
            // A type alone is no expression.
            type_(p);
            p.error("java.parse.expected-expression");
            m.complete(p, SyntaxKind::ERROR)
        }
        _ => {
            m.abandon(p);
            return None;
        }
    };
    Some(done)
}

/// `( expression )` after `if`, `while`, `switch` and the like; the parentheses are not a
/// node of their own.
pub(crate) fn paren_expr(p: &mut Parser<'_>) {
    if !p.at(L_PAREN) {
        p.expect(L_PAREN);
        return;
    }
    let group = p.open(L_PAREN);
    expr(p);
    finish_group(p, group, R_PAREN);
}

/// `new A<>(args) { body }`, `new int[n][]`, `new String[] {"a"}`, after an optional outer
/// expression (`outer.new Inner()`), started at `m`.
fn creation(p: &mut Parser<'_>, m: Marker) -> CompletedMarker {
    p.bump(NEW_KW);
    if p.at(L_ANGLE) {
        type_args(p);
    }
    if non_array_type(p).is_none() {
        p.error("java.parse.expected-type");
        return m.complete(p, NEW_EXPR);
    }
    if p.at(L_BRACK) || at_annotation(p) {
        // Sizes first, then empty brackets, then perhaps the elements.
        // An annotated `[]` is no size: the empty brackets after them.
        while p.at(L_BRACK) && !p.nth_at(1, R_BRACK) || at_annotation(p) && !at_dim(p) {
            let dim = p.start();
            while at_annotation(p) {
                annotation(p);
            }
            if !p.at(L_BRACK) {
                // Annotations that annotate no dimension.
                p.expect(L_BRACK);
                dim.complete(p, DIM_EXPR);
                break;
            }
            let group = p.open(L_BRACK);
            expr(p);
            finish_group(p, group, R_BRACK);
            dim.complete(p, DIM_EXPR);
        }
        trailing_dims(p);
        if p.at(L_CURLY) {
            array_init(p);
        }
        return m.complete(p, ARRAY_CREATION);
    }
    arguments(p);
    if p.at(L_CURLY) {
        super::decls::class_body(p);
    }
    m.complete(p, NEW_EXPR)
}

/// `{a, {b, c}, }`
pub(crate) fn array_init(p: &mut Parser<'_>) {
    let m = p.start();
    let list = p.open(L_CURLY);
    while !p.at_close(&list) {
        variable_init(p);
        if !p.at_close(&list) && !p.eat(COMMA) {
            break;
        }
    }
    finish_group(p, list, R_CURLY);
    m.complete(p, ARRAY_INIT);
}

/// What initializes a variable: an expression, or the elements of an array.
pub(crate) fn variable_init(p: &mut Parser<'_>) {
    if p.nested(variable_init_here).is_none() {
        too_deep(p);
    }
}

fn variable_init_here(p: &mut Parser<'_>) {
    if p.at(L_CURLY) {
        array_init(p);
    } else {
        expr(p);
    }
}

/// `(a, b)`
pub(crate) fn arguments(p: &mut Parser<'_>) {
    let m = p.start();
    if !p.at(L_PAREN) {
        p.expect(L_PAREN);
        m.complete(p, ARGUMENTS);
        return;
    }
    let list = p.open(L_PAREN);
    while !p.at_close(&list) {
        if p.at(COMMA) {
            // `f(a, , b)`: an argument is missing; the others still count.
            p.error("java.parse.expected-expression");
            p.bump(COMMA);
            continue;
        }
        if expr_bp(p, ASSIGN).is_none() || (!p.at_close(&list) && !p.eat(COMMA)) {
            break;
        }
    }
    finish_group(p, list, R_PAREN);
    m.complete(p, ARGUMENTS);
}

/// `::name` or `::new`, after the expression or type started at `m`.
fn method_ref_rest(p: &mut Parser<'_>, m: Marker) -> CompletedMarker {
    p.expect(COLON2);
    if p.at(L_ANGLE) {
        type_args(p);
    }
    if !p.eat(NEW_KW) {
        name(p);
    }
    m.complete(p, METHOD_REF)
}

/// Member accesses, calls, indexing, method references and `++`/`--` after an operand.
fn postfix(p: &mut Parser<'_>, mut lhs: CompletedMarker) -> CompletedMarker {
    loop {
        lhs = match p.current() {
            DOT => {
                let m = lhs.precede(p);
                p.bump(DOT);
                match p.current() {
                    NEW_KW => creation(p, m),
                    THIS_KW => {
                        p.bump(THIS_KW);
                        m.complete(p, THIS_EXPR)
                    }
                    SUPER_KW if p.nth_at(1, L_PAREN) => {
                        p.bump(SUPER_KW);
                        arguments(p);
                        m.complete(p, CONSTRUCTOR_CALL)
                    }
                    SUPER_KW => {
                        p.bump(SUPER_KW);
                        m.complete(p, SUPER_EXPR)
                    }
                    CLASS_KW => {
                        p.bump(CLASS_KW);
                        m.complete(p, CLASS_LITERAL)
                    }
                    L_ANGLE => {
                        type_args(p);
                        if p.eat(THIS_KW) || p.eat(SUPER_KW) {
                            arguments(p);
                            m.complete(p, CONSTRUCTOR_CALL)
                        } else {
                            name(p);
                            arguments(p);
                            m.complete(p, METHOD_CALL)
                        }
                    }
                    _ => {
                        name(p);
                        if p.at(L_PAREN) {
                            arguments(p);
                            m.complete(p, METHOD_CALL)
                        } else {
                            m.complete(p, FIELD_ACCESS)
                        }
                    }
                }
            }
            L_BRACK => {
                let m = lhs.precede(p);
                let group = p.open(L_BRACK);
                expr(p);
                finish_group(p, group, R_BRACK);
                m.complete(p, ARRAY_ACCESS)
            }
            COLON2 => {
                let m = lhs.precede(p);
                method_ref_rest(p, m)
            }
            PLUS2 | MINUS2 => {
                let m = lhs.precede(p);
                p.bump_any();
                m.complete(p, POSTFIX_EXPR)
            }
            _ => return lhs,
        };
    }
}

/// An element value of an annotation: an expression, an annotation, or `{...}` of them.
pub(crate) fn element_value(p: &mut Parser<'_>) {
    if p.nested(element_value_here).is_none() {
        too_deep(p);
    }
}

fn element_value_here(p: &mut Parser<'_>) {
    if at_annotation(p) {
        annotation(p);
    } else if p.at(L_CURLY) {
        let m = p.start();
        let list = p.open(L_CURLY);
        while !p.at_close(&list) {
            element_value(p);
            if !p.at_close(&list) && !p.eat(COMMA) {
                break;
            }
        }
        finish_group(p, list, R_CURLY);
        m.complete(p, ELEMENT_ARRAY);
    } else {
        expr(p);
    }
}

#[cfg(test)]
#[path = "exprs_test.rs"]
mod tests;
