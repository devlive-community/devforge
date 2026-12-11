use crate::ast::{AstNode, support};
use crate::{GreenNodeBuilder, SyntaxKind, SyntaxNode};

#[path = "fixture/kinds.rs"]
mod kinds;
#[allow(dead_code)]
#[path = "fixture/nodes.rs"]
mod nodes;

use kinds::*;
use nodes::{Expr, File, Stmt};

/// `let mut x = 1 + 2; 3;`
fn file() -> File {
    let mut b = GreenNodeBuilder::new();
    let token = |b: &mut GreenNodeBuilder<'_>, kind: SyntaxKind, text: &str| b.token(kind, text);
    b.start_node(FILE);
    b.start_node(LET);
    token(&mut b, LET_KW, "let");
    token(&mut b, WHITESPACE, " ");
    token(&mut b, MUT_KW, "mut");
    token(&mut b, WHITESPACE, " ");
    b.start_node(NAME);
    token(&mut b, IDENT, "x");
    b.finish_node();
    token(&mut b, EQ, "=");
    b.start_node(BINARY);
    b.start_node(LITERAL);
    token(&mut b, NUMBER, "1");
    b.finish_node();
    token(&mut b, PLUS, "+");
    b.start_node(LITERAL);
    token(&mut b, NUMBER, "2");
    b.finish_node();
    b.finish_node();
    token(&mut b, SEMICOLON, ";");
    b.finish_node();
    b.start_node(EXPR_STMT);
    b.start_node(LITERAL);
    token(&mut b, NUMBER, "3");
    b.finish_node();
    token(&mut b, SEMICOLON, ";");
    b.finish_node();
    b.finish_node();
    File::cast(SyntaxNode::new_root(b.finish())).expect("file")
}

#[test]
fn generated_nodes_give_their_children() {
    let file = file();
    let stmts: Vec<Stmt> = file.stmts().collect();
    assert_eq!(stmts.len(), 2);
    let Stmt::Let(binding) = &stmts[0] else {
        panic!("a let first");
    };
    assert!(binding.mut_kw_token().is_some());
    assert_eq!(
        binding.name().map(|name| name.syntax().text()),
        Some("x".into())
    );
    let Some(Expr::Binary(sum)) = binding.expr() else {
        panic!("a sum");
    };
    let side = |expr: Option<Expr>| expr.map(|expr| expr.syntax().text());
    assert_eq!(side(sum.lhs()), Some("1".into()));
    assert_eq!(side(sum.rhs()), Some("2".into()));
    assert_eq!(sum.op().map(|op| op.text().to_string()), Some("+".into()));
    let Stmt::ExprStmt(last) = &stmts[1] else {
        panic!("an expression last");
    };
    assert!(last.semicolon_token().is_some());
    assert!(matches!(last.expr(), Some(Expr::Literal(_))));
    // A node of another kind is not a file.
    assert!(File::cast(binding.syntax().clone()).is_none());
    assert_eq!(support::children::<Stmt>(file.syntax()).count(), 2);
}

#[test]
fn generated_kinds_know_their_names_and_spelling() {
    assert_eq!(kinds::name(LET), Some("LET"));
    assert_eq!(kinds::name(IDENT), Some("IDENT"));
    assert_eq!(kinds::name(SyntaxKind::ERROR), None);
    assert_eq!(kinds::text(SEMICOLON), Some(";"));
    assert_eq!(kinds::text(IDENT), None);
    assert_eq!(kinds::keyword("mut"), Some(MUT_KW));
    assert_eq!(kinds::keyword("+"), None);
    assert_eq!(kinds::punctuation("-"), Some(MINUS));
    assert_eq!(LET.language(), kinds::LANGUAGE);
}
