//! A toy language through the whole pipeline:
//!
//! ```text
//! file  = stmt*
//! stmt  = 'let' NAME '=' expr ';' | '{' stmt* '}' | expr ';'
//! expr  = term (('+' | '>>') term)*
//! term  = NUM | NAME | '(' NAME ')' term | '(' expr ')'
//! ```
//! Comments right above a `let` (no blank line between) belong to it.

use devforge_syntax::{LanguageId, NodeCache, NodeOrToken, SyntaxKind, SyntaxNode};

use super::{SyntaxError, SyntaxRules, Trivia, parse, parse_with_cache};
use crate::lexed::Lexed;
use crate::parser::Parser;
use crate::token_set::TokenSet;

const fn kind(local: u16) -> SyntaxKind {
    SyntaxKind::new(LanguageId::new(9), local)
}
const NUM: SyntaxKind = kind(1);
const NAME: SyntaxKind = kind(2);
const LET: SyntaxKind = kind(3);
const EQ: SyntaxKind = kind(4);
const SEMI: SyntaxKind = kind(5);
const PLUS: SyntaxKind = kind(6);
const GT: SyntaxKind = kind(7);
const LPAREN: SyntaxKind = kind(8);
const RPAREN: SyntaxKind = kind(9);
const SPACE: SyntaxKind = kind(10);
const COMMENT: SyntaxKind = kind(11);
const JUNK: SyntaxKind = kind(12);
const SHR: SyntaxKind = kind(13);
const LBRACE: SyntaxKind = kind(14);
const RBRACE: SyntaxKind = kind(15);
const LBRACK: SyntaxKind = kind(16);
const RBRACK: SyntaxKind = kind(17);
const FILE: SyntaxKind = kind(256);
const LET_STMT: SyntaxKind = kind(257);
const EXPR_STMT: SyntaxKind = kind(258);
const BINARY: SyntaxKind = kind(259);
const LITERAL: SyntaxKind = kind(260);
const NAME_REF: SyntaxKind = kind(261);
const CAST: SyntaxKind = kind(262);
const PAREN: SyntaxKind = kind(263);
const BLOCK: SyntaxKind = kind(264);

fn name(kind: SyntaxKind) -> String {
    let names = [
        "?", "NUM", "NAME", "LET", "EQ", "SEMI", "PLUS", "GT", "LPAREN", "RPAREN", "SPACE",
        "COMMENT", "JUNK", "SHR", "LBRACE", "RBRACE", "LBRACK", "RBRACK",
    ];
    let nodes = [
        "FILE",
        "LET_STMT",
        "EXPR_STMT",
        "BINARY",
        "LITERAL",
        "NAME_REF",
        "CAST",
        "PAREN",
        "BLOCK",
    ];
    if kind.is_error() {
        return "ERROR".into();
    }
    let local = usize::from(kind.local());
    names
        .get(local)
        .or_else(|| nodes.get(local.wrapping_sub(256)))
        .unwrap_or(&"?")
        .to_string()
}

fn lex(text: &str) -> Lexed<'_> {
    let mut lexed = Lexed::new(text);
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let c = rest.chars().next().unwrap_or(' ');
        let run = |pred: fn(char) -> bool| rest.find(|c| !pred(c)).unwrap_or(rest.len());
        let (kind, len) = match c {
            ' ' | '\n' => (SPACE, run(|c| c == ' ' || c == '\n')),
            '0'..='9' => (NUM, run(|c| c.is_ascii_digit())),
            'a'..='z' => {
                let len = run(|c| c.is_ascii_lowercase());
                (if &rest[..len] == "let" { LET } else { NAME }, len)
            }
            '/' if bytes.get(at + 1) == Some(&b'/') => {
                (COMMENT, rest.find('\n').unwrap_or(rest.len()))
            }
            '=' => (EQ, 1),
            ';' => (SEMI, 1),
            '+' => (PLUS, 1),
            '>' => (GT, 1),
            '(' => (LPAREN, 1),
            ')' => (RPAREN, 1),
            '{' => (LBRACE, 1),
            '}' => (RBRACE, 1),
            '[' => (LBRACK, 1),
            ']' => (RBRACK, 1),
            _ => (JUNK, c.len_utf8()),
        };
        lexed.push(kind, len);
        if kind == JUNK {
            lexed.error("toy.unknown-character");
        }
        at += len;
    }
    lexed
}

struct Rules;

impl SyntaxRules for Rules {
    fn is_trivia(&self, kind: SyntaxKind) -> bool {
        kind == SPACE || kind == COMMENT
    }

    fn attached_trivia(&self, kind: SyntaxKind, trivia: &[Trivia<'_>]) -> usize {
        if kind != LET_STMT {
            return 0;
        }
        // Back from the node: comments, and the line breaks between them, until a blank line.
        let mut attached = 0;
        for (n, one) in trivia.iter().enumerate().rev() {
            match one.kind {
                COMMENT => attached = trivia.len() - n,
                SPACE if one.text.matches('\n').count() < 2 => {}
                _ => break,
            }
        }
        attached
    }

    fn brackets(&self) -> &[(SyntaxKind, SyntaxKind)] {
        &[(LPAREN, RPAREN), (LBRACE, RBRACE), (LBRACK, RBRACK)]
    }
}

const STMT_START: TokenSet = TokenSet::new(&[LET, NUM, NAME, LPAREN, LBRACE]);

fn file(p: &mut Parser<'_>) {
    while !p.at_end() {
        if p.at_set(STMT_START) {
            stmt(p);
        } else {
            p.err_recover("toy.expected-statement", STMT_START);
        }
    }
}

fn stmt(p: &mut Parser<'_>) {
    let m = p.start();
    if p.at(LBRACE) {
        let block = p.open(LBRACE);
        while !p.at_close(&block) {
            if p.at_set(STMT_START) {
                stmt(p);
            } else {
                p.err_recover("toy.expected-statement", STMT_START);
            }
        }
        p.close(block, RBRACE);
        m.complete(p, BLOCK);
    } else if p.eat(LET) {
        if !p.at(NAME) {
            p.err_skip_to("toy.expected-name", TokenSet::new(&[EQ, SEMI]));
        }
        p.eat(NAME);
        p.expect(EQ);
        expr(p);
        p.expect(SEMI);
        m.complete(p, LET_STMT);
    } else {
        expr(p);
        p.expect(SEMI);
        m.complete(p, EXPR_STMT);
    }
}

fn expr(p: &mut Parser<'_>) {
    let Some(mut left) = term(p) else { return };
    loop {
        if p.at(PLUS) {
            let m = left.precede(p);
            p.bump(PLUS);
            term(p);
            left = m.complete(p, BINARY);
        } else if p.at_joined(&[GT, GT]) {
            let m = left.precede(p);
            p.bump_joined(SHR, 2);
            term(p);
            left = m.complete(p, BINARY);
        } else {
            return;
        }
    }
}

fn term(p: &mut Parser<'_>) -> Option<crate::CompletedMarker> {
    let m = p.start();
    match p.current() {
        NUM => {
            p.bump(NUM);
            Some(m.complete(p, LITERAL))
        }
        NAME => {
            p.bump(NAME);
            Some(m.complete(p, NAME_REF))
        }
        LPAREN => {
            // `(a) b` is a cast; anything else in brackets is grouping.
            let cast = p.speculate(|p| {
                p.bump(LPAREN);
                p.eat(NAME).then_some(())?;
                p.eat(RPAREN).then_some(())?;
                matches!(p.current(), NUM | NAME | LPAREN).then_some(())
            });
            if cast.is_some() {
                term(p);
                return Some(m.complete(p, CAST));
            }
            p.bump(LPAREN);
            expr(p);
            p.expect(RPAREN);
            Some(m.complete(p, PAREN))
        }
        _ => {
            m.abandon(p);
            p.error("toy.expected-expression");
            None
        }
    }
}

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
