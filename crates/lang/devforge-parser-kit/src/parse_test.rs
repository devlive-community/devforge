//! The toy language (see [`crate::toy`]) through the whole pipeline.

use devforge_syntax::{NodeCache, NodeOrToken, SyntaxNode};

use super::{SyntaxError, parse, parse_with_cache};
use crate::toy::*;

fn run(text: &str) -> (SyntaxNode, Vec<SyntaxError>) {
    let lexed = lex(text);
    let parse = parse(&lexed, &Rules, FILE, file);
    let tree = parse.syntax();
    assert_eq!(tree.text(), text, "the tree keeps every byte");
    (tree, parse.errors)
}

fn tree(text: &str) -> String {
    run(text).0.debug_tree_with(name)
}

#[test]
fn wraps_left_operands_and_joins_shifts() {
    assert_eq!(
        tree("1 + a >> 2;"),
        "\
FILE@0..11
  EXPR_STMT@0..11
    BINARY@0..10
      BINARY@0..5
        LITERAL@0..1
          NUM@0..1 \"1\"
        SPACE@1..2 \" \"
        PLUS@2..3 \"+\"
        SPACE@3..4 \" \"
        NAME_REF@4..5
          NAME@4..5 \"a\"
      SPACE@5..6 \" \"
      SHR@6..8 \">>\"
      SPACE@8..9 \" \"
      LITERAL@9..10
        NUM@9..10 \"2\"
    SEMI@10..11 \";\"
"
    );
    // Apart, the two `>` are not a shift.
    let (_, errors) = run("a > > b;");
    assert_eq!(errors.first().map(|e| e.code), Some("syntax.expected"));
}

#[test]
fn speculates_between_casts_and_grouping() {
    let kinds = |text: &str| -> Vec<String> {
        run(text)
            .0
            .descendants()
            .skip(2)
            .map(|node| name(node.kind()))
            .collect()
    };
    assert_eq!(kinds("(a) 1;"), ["CAST", "LITERAL"]);
    assert_eq!(kinds("(a);"), ["PAREN", "NAME_REF"]);
    assert_eq!(
        kinds("(a + 1);"),
        ["PAREN", "BINARY", "NAME_REF", "LITERAL"]
    );
}

#[test]
fn comments_above_a_let_belong_to_it() {
    let (tree, errors) = run("// lone\n\n// about x\nlet x = 1; // after\n");
    assert!(errors.is_empty(), "{errors:?}");
    let stmt = tree.first_child().expect("let");
    assert_eq!(stmt.text(), "// about x\nlet x = 1;");
    let file_tokens: Vec<_> = tree
        .children_with_tokens()
        .filter_map(|element| element.into_token())
        .map(|token| name(token.kind()))
        .collect();
    assert_eq!(
        file_tokens,
        ["COMMENT", "SPACE", "SPACE", "COMMENT", "SPACE"]
    );
}

#[test]
fn reports_and_recovers() {
    let (tree, errors) = run("let = 1 let y = ; ) 2;");
    let at = |error: &SyntaxError| (error.code, error.offset.raw(), error.expected.map(name));
    assert_eq!(
        errors.iter().map(at).collect::<Vec<_>>(),
        [
            ("toy.expected-name", 3, None),
            ("syntax.expected", 7, Some("SEMI".into())),
            ("toy.expected-expression", 15, None),
            ("toy.expected-statement", 18, None),
        ]
    );
    let stmts: Vec<_> = tree.children().map(|node| name(node.kind())).collect();
    assert_eq!(stmts, ["LET_STMT", "LET_STMT", "ERROR", "EXPR_STMT"]);
}

#[test]
fn whatever_the_grammar_leaves_is_kept() {
    let lexed = lex("1; 2 £ 3");
    let parse = parse(&lexed, &Rules, FILE, stmt);
    let tree = parse.syntax();
    assert_eq!(tree.text(), "1; 2 £ 3");
    assert_eq!(name(tree.last_child().expect("rest").kind()), "ERROR");
    let codes: Vec<_> = parse
        .errors
        .iter()
        .map(|e| (e.code, e.offset.raw()))
        .collect();
    assert_eq!(
        codes,
        [("syntax.unexpected", 3), ("toy.unknown-character", 5)]
    );
    // Nothing at all is still a tree.
    let empty = lex("");
    assert_eq!(
        parse_with_cache(&empty, &Rules, FILE, file, &mut NodeCache::new())
            .syntax()
            .text(),
        ""
    );
}

/// The statements as nested brackets: nodes by name, tokens by text, trivia left out.
fn shape(text: &str) -> String {
    fn walk(node: &SyntaxNode, out: &mut Vec<String>) {
        let mut parts = Vec::new();
        for element in node.children_with_tokens() {
            match element {
                NodeOrToken::Node(child) => walk(&child, &mut parts),
                NodeOrToken::Token(token) if token.kind() != SPACE => {
                    parts.push(token.text().to_string());
                }
                NodeOrToken::Token(_) => {}
            }
        }
        out.push(format!("{}({})", name(node.kind()), parts.join(" ")));
    }
    let mut out = Vec::new();
    for stmt in run(text).0.children() {
        walk(&stmt, &mut out);
    }
    out.join(" ")
}

#[test]
fn a_block_ends_at_its_own_brace() {
    // The stray `)` is an error inside the block, and does not end it.
    assert_eq!(
        shape("{ 1; ) 2; } 3;"),
        "BLOCK({ EXPR_STMT(LITERAL(1) ;) ERROR()) EXPR_STMT(LITERAL(2) ;) }) EXPR_STMT(LITERAL(3) ;)"
    );
    // A brace closes the nearest open one: the outer block, left open, runs to the end.
    assert_eq!(
        shape("{ { 1; } 2;"),
        "BLOCK({ BLOCK({ EXPR_STMT(LITERAL(1) ;) }) EXPR_STMT(LITERAL(2) ;))"
    );
    let (_, errors) = run("{ { 1; } 2;");
    let expected: Vec<_> = errors
        .iter()
        .map(|e| (e.offset.raw(), e.expected.map(name)))
        .collect();
    assert_eq!(expected, [(11, Some("RBRACE".into()))]);
    assert_eq!(
        shape("{ { 1; 2; }"),
        "BLOCK({ BLOCK({ EXPR_STMT(LITERAL(1) ;) EXPR_STMT(LITERAL(2) ;) }))"
    );
    // The last brace closes nothing.
    assert_eq!(
        shape("{ 1; { 2; } }}"),
        "BLOCK({ EXPR_STMT(LITERAL(1) ;) BLOCK({ EXPR_STMT(LITERAL(2) ;) }) }) ERROR(})"
    );
}

#[test]
fn recovery_skips_bracketed_groups_whole() {
    // A group the statement level cannot use is one error, `;` inside it included.
    assert_eq!(
        shape("[a; b] 3;"),
        "ERROR([ a ; b ]) EXPR_STMT(LITERAL(3) ;)"
    );
    // Skipping to an anchor passes over the `;` inside the brackets.
    assert_eq!(
        shape("let 5 (6;) = 1;"),
        "LET_STMT(let ERROR(5 ( 6 ; )) = LITERAL(1) ;)"
    );
    // Nothing is skipped past the block's own closing brace.
    assert_eq!(shape("{ let 5 }"), "BLOCK({ LET_STMT(let ERROR(5)) })");
}
