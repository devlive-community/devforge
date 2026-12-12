//! Files: the package, imports, modules, and the declarations at the top.

use devforge_java_syntax::kinds::*;
use devforge_parser_kit::{Parser, TokenSet};

use super::anchors::at_stray_statement;
use super::decls::{declaration, stray_statement};
use super::{at_word, expect_word, modifiers, nth_word, qualified_name};

/// Where declarations at the top of a file can start again after an error.
const TOP_ANCHORS: TokenSet = super::types::PRIMITIVES.union(TokenSet::new(&[
    PACKAGE_KW,
    IMPORT_KW,
    CLASS_KW,
    INTERFACE_KW,
    ENUM_KW,
    AT,
    SEMICOLON,
    PUBLIC_KW,
    PROTECTED_KW,
    PRIVATE_KW,
    STATIC_KW,
    ABSTRACT_KW,
    FINAL_KW,
    STRICTFP_KW,
    L_ANGLE,
]));

/// A whole file.
pub(crate) fn source_file(p: &mut Parser<'_>) {
    while !p.at_end() {
        if p.at(IMPORT_KW) {
            import_decl(p);
        } else if p.at(SEMICOLON) {
            let m = p.start();
            p.bump(SEMICOLON);
            m.complete(p, EMPTY_DECL);
        } else {
            top_level_item(p);
        }
    }
}

/// True at `module` or `open module` starting a module declaration.
fn at_module(p: &Parser<'_>) -> bool {
    (at_word(p, "module") && p.nth_at(1, IDENT)) || (at_word(p, "open") && nth_word(p, 1, "module"))
}

fn top_level_item(p: &mut Parser<'_>) {
    if at_stray_statement(p) {
        stray_statement(p);
        return;
    }
    let m = p.start();
    let had_modifiers = modifiers(p).is_some();
    if p.at(PACKAGE_KW) {
        package_rest(p);
        m.complete(p, PACKAGE_DECL);
    } else if at_module(p) {
        module_rest(p);
        m.complete(p, MODULE_DECL);
    } else if let Err(m) = declaration(p, m) {
        // Nothing here declares anything: keep the rest up to the next declaration as an error.
        p.error("java.parse.expected-declaration");
        if !had_modifiers {
            p.bump_any();
        }
        while !p.at_end() && !p.at_set(TOP_ANCHORS) && !at_module(p) {
            p.bump_any();
        }
        m.complete(p, devforge_syntax::SyntaxKind::ERROR);
    }
}

/// `package a.b;`, after its annotations.
fn package_rest(p: &mut Parser<'_>) {
    p.bump(PACKAGE_KW);
    qualified_name(p);
    p.expect(SEMICOLON);
}

/// `import a.b.C;`, `import static a.B.*;`, `import module a.b;`
fn import_decl(p: &mut Parser<'_>) {
    let m = p.start();
    p.bump(IMPORT_KW);
    p.eat(STATIC_KW);
    if at_word(p, "module") && p.nth_at(1, IDENT) {
        p.bump_as(MODULE_KW);
    }
    qualified_name(p);
    if p.at(DOT) && p.nth_at(1, STAR) {
        p.bump(DOT);
        p.bump(STAR);
    }
    p.expect(SEMICOLON);
    m.complete(p, IMPORT_DECL);
}

/// `open module a.b { ... }`, after its annotations.
fn module_rest(p: &mut Parser<'_>) {
    if at_word(p, "open") {
        p.bump_as(OPEN_KW);
    }
    p.bump_as(MODULE_KW);
    qualified_name(p);
    if !p.at(L_CURLY) {
        p.expect(L_CURLY);
        return;
    }
    let body = p.open(L_CURLY);
    while !p.at_close(&body) {
        directive(p);
    }
    p.close(body, R_CURLY);
}

fn directive(p: &mut Parser<'_>) {
    let m = p.start();
    let kind = match p.nth_text(0) {
        "requires" if p.at(IDENT) => {
            p.bump_as(REQUIRES_KW);
            loop {
                // `transitive` is a modifier unless it is the module's name.
                if at_word(p, "transitive") && (p.nth_at(1, IDENT) || p.nth_at(1, STATIC_KW)) {
                    p.bump_as(TRANSITIVE_KW);
                } else if !p.eat(STATIC_KW) {
                    break;
                }
            }
            qualified_name(p);
            REQUIRES_DIRECTIVE
        }
        word @ ("exports" | "opens") if p.at(IDENT) => {
            p.bump_as(if word == "exports" {
                EXPORTS_KW
            } else {
                OPENS_KW
            });
            qualified_name(p);
            if at_word(p, "to") {
                p.bump_as(TO_KW);
                names(p);
            }
            if word == "exports" {
                EXPORTS_DIRECTIVE
            } else {
                OPENS_DIRECTIVE
            }
        }
        "uses" if p.at(IDENT) => {
            p.bump_as(USES_KW);
            qualified_name(p);
            USES_DIRECTIVE
        }
        "provides" if p.at(IDENT) => {
            p.bump_as(PROVIDES_KW);
            qualified_name(p);
            // Without `with`, what follows is still the implementations.
            if expect_word(p, "with", WITH_KW) || p.at(IDENT) {
                names(p);
            }
            PROVIDES_DIRECTIVE
        }
        _ => {
            // One error up to the end of the would-be directive.
            p.error("java.parse.expected-directive");
            p.bump_any();
            while !p.at_end() && !p.at(SEMICOLON) && !p.at(R_CURLY) && !at_directive(p) {
                p.bump_any();
            }
            p.eat(SEMICOLON);
            m.complete(p, devforge_syntax::SyntaxKind::ERROR);
            return;
        }
    };
    p.expect(SEMICOLON);
    m.complete(p, kind);
}

fn at_directive(p: &Parser<'_>) -> bool {
    ["requires", "exports", "opens", "uses", "provides"]
        .iter()
        .any(|word| at_word(p, word))
}

/// `a.B, c.D`
fn names(p: &mut Parser<'_>) {
    qualified_name(p);
    while p.eat(COMMA) {
        qualified_name(p);
    }
}

#[cfg(test)]
#[path = "items_test.rs"]
mod tests;
