//! Statements.

use devforge_java_syntax::kinds::*;
use devforge_parser_kit::{Delimited, Parser, TokenSet};
use devforge_syntax::SyntaxKind;

use super::anchors::{at_brace_end, at_member_in_block};
use super::decls::{at_type_decl, declaration, declarator_rest};
use super::exprs::{CASE_LABEL, expr, expr_bp, paren_expr};
use super::patterns::{at_pattern, pattern};
use super::types::{PRIMITIVES, type_};
use super::{at_annotation, at_modifier, at_word, modifiers, name, too_deep};

/// Tokens an expression can start with.
pub(crate) const EXPR_START: TokenSet = PRIMITIVES.union(TokenSet::new(&[
    IDENT,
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
    THIS_KW,
    SUPER_KW,
    NEW_KW,
    SWITCH_KW,
    L_PAREN,
    PLUS,
    MINUS,
    BANG,
    TILDE,
    PLUS2,
    MINUS2,
]));

/// Tokens a statement always starts with and the statement grammar always consumes: where a
/// block goes on after an error.
const STMT_RECOVERY: TokenSet = EXPR_START.union(TokenSet::new(&[
    SYNCHRONIZED_KW,
    L_CURLY,
    SEMICOLON,
    IF_KW,
    WHILE_KW,
    DO_KW,
    FOR_KW,
    RETURN_KW,
    BREAK_KW,
    CONTINUE_KW,
    THROW_KW,
    TRY_KW,
    ASSERT_KW,
    FINAL_KW,
    CLASS_KW,
    INTERFACE_KW,
    ENUM_KW,
    AT,
]));

/// `{ statements }`
pub(crate) fn block(p: &mut Parser<'_>) {
    let m = p.start();
    if p.at(L_CURLY) {
        block_contents(p);
    } else {
        p.expect(L_CURLY);
    }
    m.complete(p, BLOCK);
}

/// A block's braces and statements, inside its node: also how a block is parsed again.
pub(crate) fn block_contents(p: &mut Parser<'_>) {
    let body = p.open(L_CURLY);
    while !at_brace_end(p, &body) {
        if at_member_in_block(p) {
            // The block was left open: what follows belongs to the class.
            break;
        }
        statement(p);
    }
    p.close(body, R_CURLY);
}

/// An expression where the grammar needs one, or an error where none starts.
fn expression(p: &mut Parser<'_>) {
    expr(p);
}

/// True where `yield` starts a yield statement rather than naming something.
fn at_yield(p: &Parser<'_>) -> bool {
    at_word(p, "yield")
        && !matches!(
            p.nth(1),
            k if [EQ, DOT, L_BRACK, SEMICOLON, PLUS2, MINUS2, PLUS_EQ, MINUS_EQ, STAR_EQ,
                  SLASH_EQ, PERCENT_EQ, AMP_EQ, PIPE_EQ, CARET_EQ, SHL_EQ, COLON].contains(&k)
        )
        // `yield();` yields nothing, so it calls a method named `yield`, as older code may.
        && !(p.nth_at(1, L_PAREN) && p.nth_at(2, R_PAREN))
}

/// True where a local variable declaration starts: modifiers, or a type and then a name and
/// what follows a declared name.
pub(crate) fn at_local_var(p: &mut Parser<'_>) -> bool {
    if p.at(FINAL_KW) || at_annotation(p) {
        return true;
    }
    if !p.at(IDENT) && !p.at_set(PRIMITIVES) {
        return false;
    }
    let mut found = false;
    p.speculate(|p| {
        found = type_(p).is_some()
            && p.at(IDENT)
            && [EQ, SEMICOLON, COMMA, L_BRACK, COLON].contains(&p.nth(1));
        None::<()>
    });
    found
}

/// One statement.
pub(crate) fn statement(p: &mut Parser<'_>) {
    if p.nested(statement_here).is_none() {
        too_deep(p);
    }
}

fn statement_here(p: &mut Parser<'_>) {
    let kind = p.current();
    match kind {
        L_CURLY => block(p),
        SEMICOLON => {
            let m = p.start();
            p.bump(SEMICOLON);
            m.complete(p, EMPTY_STMT);
        }
        IF_KW => if_stmt(p),
        WHILE_KW => {
            let m = p.start();
            p.bump(WHILE_KW);
            paren_expr(p);
            body(p);
            m.complete(p, WHILE_STMT);
        }
        DO_KW => {
            let m = p.start();
            p.bump(DO_KW);
            body(p);
            p.expect(WHILE_KW);
            paren_expr(p);
            p.expect(SEMICOLON);
            m.complete(p, DO_STMT);
        }
        FOR_KW => for_stmt(p),
        RETURN_KW | THROW_KW => {
            let m = p.start();
            p.bump_any();
            if kind == THROW_KW || !p.at(SEMICOLON) {
                expression(p);
            }
            p.expect(SEMICOLON);
            m.complete(
                p,
                if kind == RETURN_KW {
                    RETURN_STMT
                } else {
                    THROW_STMT
                },
            );
        }
        BREAK_KW | CONTINUE_KW => {
            let m = p.start();
            p.bump_any();
            if p.at(IDENT) {
                name(p);
            }
            p.expect(SEMICOLON);
            m.complete(
                p,
                if kind == BREAK_KW {
                    BREAK_STMT
                } else {
                    CONTINUE_STMT
                },
            );
        }
        ASSERT_KW => {
            let m = p.start();
            p.bump(ASSERT_KW);
            expression(p);
            if p.eat(COLON) {
                expression(p);
            }
            p.expect(SEMICOLON);
            m.complete(p, ASSERT_STMT);
        }
        TRY_KW => try_stmt(p),
        SWITCH_KW if p.nth_at(1, L_PAREN) && switch_is_statement(p) => {
            let m = p.start();
            p.bump(SWITCH_KW);
            paren_expr(p);
            switch_block(p);
            m.complete(p, SWITCH_STMT);
        }
        SYNCHRONIZED_KW if p.nth_at(1, L_PAREN) => {
            let m = p.start();
            p.bump(SYNCHRONIZED_KW);
            paren_expr(p);
            block(p);
            m.complete(p, SYNCHRONIZED_STMT);
        }
        _ if at_yield(p) => {
            let m = p.start();
            p.bump_as(YIELD_KW);
            expression(p);
            p.expect(SEMICOLON);
            m.complete(p, YIELD_STMT);
        }
        IDENT if p.nth_at(1, COLON) => {
            let m = p.start();
            name(p);
            p.bump(COLON);
            body(p);
            m.complete(p, LABELED_STMT);
        }
        _ => declaration_or_expression(p),
    }
}

/// `if (a) x; else if (b) y; else z;`, with `else if` chains as long as code writes them
/// and no deeper for it: each `if` after an `else` is started in the loop and all are
/// completed at the end, innermost first.
fn if_stmt(p: &mut Parser<'_>) {
    let mut open = Vec::new();
    loop {
        let m = p.start();
        p.bump(IF_KW);
        paren_expr(p);
        body(p);
        open.push(m);
        if !p.eat(ELSE_KW) {
            break;
        }
        if !p.at(IF_KW) {
            body(p);
            break;
        }
    }
    while let Some(m) = open.pop() {
        m.complete(p, IF_STMT);
    }
}

/// The statement an `if`, a loop or a label governs.
fn body(p: &mut Parser<'_>) {
    if p.at_set(STMT_RECOVERY) {
        statement(p);
    } else {
        p.error("java.parse.expected-statement");
    }
}

/// A `switch` at the start of a statement is a switch statement unless the switch is used
/// as a value: followed by `.`, an operator, or the like.
fn switch_is_statement(p: &Parser<'_>) -> bool {
    let Some(close) = p.partner(1) else {
        return true;
    };
    let block = 1 + close + 1;
    match p.partner(block) {
        Some(end) => {
            matches!(p.nth(block + end + 1), k if k != DOT && k != L_BRACK && k != QUESTION)
        }
        None => true,
    }
}

fn declaration_or_expression(p: &mut Parser<'_>) {
    // A local class, interface, enum or record.
    if at_type_decl(p) || (at_modifier(p) && modifiers_then_type_decl(p)) {
        let m = p.start();
        modifiers(p);
        if let Err(m) = declaration(p, m) {
            p.error("java.parse.expected-statement");
            m.complete(p, SyntaxKind::ERROR);
        }
        return;
    }
    if at_local_var(p) {
        local_var(p, true);
        return;
    }
    if p.at_set(EXPR_START) {
        let m = p.start();
        expr(p);
        p.expect(SEMICOLON);
        m.complete(p, EXPR_STMT);
        return;
    }
    if at_modifier(p) {
        // Modifiers no declaration follows, such as `static` in a block.
        let m = p.start();
        modifiers(p);
        p.error("java.parse.expected-statement");
        m.complete(p, SyntaxKind::ERROR);
        return;
    }
    p.err_recover("java.parse.expected-statement", STMT_RECOVERY);
}

/// True when modifiers here are followed by a type declaration.
fn modifiers_then_type_decl(p: &mut Parser<'_>) -> bool {
    let mut found = false;
    p.speculate(|p| {
        modifiers(p);
        found = at_type_decl(p);
        None::<()>
    });
    found
}

/// `final int a = 1, b;`, without its `;` in a `for`.
fn local_var(p: &mut Parser<'_>, semicolon: bool) {
    let m = p.start();
    local_var_rest(p);
    if semicolon {
        p.expect(SEMICOLON);
    }
    m.complete(p, LOCAL_VAR_DECL);
}

fn local_var_rest(p: &mut Parser<'_>) {
    modifiers(p);
    if type_(p).is_none() {
        p.error("java.parse.expected-type");
    }
    loop {
        let declarator = p.start();
        name(p);
        declarator_rest(p, declarator);
        if !p.eat(COMMA) {
            break;
        }
    }
}

fn for_stmt(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(FOR_KW);
    if !p.at(L_PAREN) {
        p.expect(L_PAREN);
        body(p);
        m.complete(p, FOR_STMT);
        return;
    }
    let header = p.open(L_PAREN);
    if for_each_header(p) {
        modifiers(p);
        type_(p);
        name(p);
        p.expect(COLON);
        expression(p);
        p.close(header, R_PAREN);
        body(p);
        m.complete(p, FOR_EACH_STMT);
        return;
    }
    if !p.at(SEMICOLON) && !p.at_close(&header) {
        if at_local_var(p) {
            local_var(p, false);
        } else {
            expr_list(p, EXPR_LIST);
        }
    }
    p.expect(SEMICOLON);
    if !p.at(SEMICOLON) && !p.at_close(&header) {
        expression(p);
    }
    p.expect(SEMICOLON);
    if !p.at_close(&header) {
        expr_list(p, FOR_UPDATE);
    }
    p.close(header, R_PAREN);
    body(p);
    m.complete(p, FOR_STMT);
}

/// True when the `for` header just opened holds a `:` before any `;`, and not one a `?`
/// waits for: `for (T x : xs)`, not `for (int i = c ? 1 : 2; ...)`.
fn for_each_header(p: &Parser<'_>) -> bool {
    let mut n = 0;
    let mut questions = 0usize;
    loop {
        match p.nth(n) {
            COLON if questions == 0 => return true,
            COLON => {
                questions -= 1;
                n += 1;
            }
            // A wildcard's `?` waits for nothing: `for (List<? extends T> l : ls)`.
            QUESTION if ![EXTENDS_KW, SUPER_KW, COMMA, R_ANGLE].contains(&p.nth(n + 1)) => {
                questions += 1;
                n += 1;
            }
            SEMICOLON | R_PAREN => return false,
            k if k == SyntaxKind::EOF => return false,
            _ => n += p.partner(n).unwrap_or(0) + 1,
        }
    }
}

/// `a, b` as a node of `kind`.
fn expr_list(p: &mut Parser<'_>, kind: SyntaxKind) {
    let m = p.start();
    loop {
        expression(p);
        if !p.eat(COMMA) {
            break;
        }
    }
    m.complete(p, kind);
}

fn try_stmt(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(TRY_KW);
    if p.at(L_PAREN) {
        resources(p);
    }
    block(p);
    while p.at(CATCH_KW) {
        let catch = p.start();
        p.bump(CATCH_KW);
        if p.at(L_PAREN) {
            let header = p.open(L_PAREN);
            modifiers(p);
            let types = p.start();
            loop {
                if type_(p).is_none() {
                    p.error("java.parse.expected-type");
                    break;
                }
                if !p.eat(PIPE) {
                    break;
                }
            }
            types.complete(p, CATCH_TYPE);
            name(p);
            p.close(header, R_PAREN);
        } else {
            p.expect(L_PAREN);
        }
        block(p);
        catch.complete(p, CATCH_CLAUSE);
    }
    if p.at(FINALLY_KW) {
        let finally = p.start();
        p.bump(FINALLY_KW);
        block(p);
        finally.complete(p, FINALLY_CLAUSE);
    }
    m.complete(p, TRY_STMT);
}

/// `(Resource r = open(); other)`
fn resources(p: &mut Parser<'_>) {
    let m = p.start();
    let list = p.open(L_PAREN);
    while !p.at_close(&list) {
        if at_local_var(p) {
            let resource = p.start();
            modifiers(p);
            type_(p);
            name(p);
            p.expect(EQ);
            expression(p);
            resource.complete(p, RESOURCE_DECL);
        } else if p.at_set(EXPR_START) {
            expr(p);
        } else {
            p.err_recover("java.parse.expected-resource", TokenSet::new(&[SEMICOLON]));
        }
        if !p.eat(SEMICOLON) && !p.at_close(&list) {
            p.expect(SEMICOLON);
            break;
        }
    }
    while !p.at_close(&list) {
        p.bump_any();
    }
    p.close(list, R_PAREN);
    m.complete(p, RESOURCE_LIST);
}

/// The braces of a switch: rules (`case A -> ...`) or groups (`case A: ...`).
pub(crate) fn switch_block(p: &mut Parser<'_>) {
    let m = p.start();
    if p.at(L_CURLY) {
        switch_block_contents(p);
    } else {
        p.expect(L_CURLY);
    }
    m.complete(p, SWITCH_BLOCK);
}

/// A switch block's braces and entries, inside its node: also how it is parsed again.
pub(crate) fn switch_block_contents(p: &mut Parser<'_>) {
    let body = p.open(L_CURLY);
    while !at_brace_end(p, &body) {
        if p.at(CASE_KW) || p.at(DEFAULT_KW) {
            switch_entry(p, &body);
        } else {
            p.err_recover(
                "java.parse.expected-case",
                TokenSet::new(&[CASE_KW, DEFAULT_KW]),
            );
        }
    }
    p.close(body, R_CURLY);
}

fn switch_entry(p: &mut Parser<'_>, body: &Delimited) {
    let m = p.start();
    switch_label(p);
    if p.eat(ARROW) {
        if p.at(L_CURLY) {
            block(p);
        } else if p.at(THROW_KW) {
            statement(p);
        } else {
            expression(p);
            p.expect(SEMICOLON);
        }
        m.complete(p, SWITCH_RULE);
        return;
    }
    p.expect(COLON);
    // More labels before the statements belong to the same group.
    while p.at(CASE_KW) || at_default_label(p) {
        switch_label(p);
        p.expect(COLON);
    }
    while !at_brace_end(p, body) && !p.at(CASE_KW) && !at_default_label(p) {
        statement(p);
    }
    m.complete(p, SWITCH_GROUP);
}

/// True at `default:` or `default ->`.
fn at_default_label(p: &Parser<'_>) -> bool {
    p.at(DEFAULT_KW) && (p.nth_at(1, COLON) || p.nth_at(1, ARROW))
}

/// `case A, B`, `case String s when s.isEmpty()`, `case null, default` or `default`.
fn switch_label(p: &mut Parser<'_>) {
    let m = p.start();
    if p.eat(DEFAULT_KW) {
        m.complete(p, SWITCH_LABEL);
        return;
    }
    p.bump(CASE_KW);
    loop {
        case_label(p);
        if !p.eat(COMMA) {
            break;
        }
    }
    if at_word(p, "when") {
        let guard = p.start();
        p.bump_as(WHEN_KW);
        // No lambda: in `when (a || b) -> ...` the arrow starts the rule.
        if expr_bp(p, CASE_LABEL).is_none() {
            p.error("java.parse.expected-expression");
        }
        guard.complete(p, GUARD);
    }
    m.complete(p, SWITCH_LABEL);
}

/// One label of a `case`: a pattern, `default` (after `null`), or a constant.
fn case_label(p: &mut Parser<'_>) {
    if p.at(DEFAULT_KW) {
        let m = p.start();
        p.bump(DEFAULT_KW);
        m.complete(p, DEFAULT_CASE_LABEL);
    } else if at_pattern(p) {
        pattern(p);
    } else if expr_bp(p, CASE_LABEL).is_none() {
        p.error("java.parse.expected-expression");
    }
}

#[cfg(test)]
#[path = "stmts_test.rs"]
mod tests;
