//! A toy language for the parser kit's tests:
//!
//! ```text
//! file  = stmt*
//! stmt  = 'let' NAME '=' expr ';' | '{' stmt* '}' | expr ';'
//! expr  = term (('+' | '>>') term)*
//! term  = NUM | NAME | '(' NAME ')' term | '(' expr ')'
//! ```
//! Comments right above a `let` (no blank line between) belong to it.

use devforge_syntax::{LanguageId, SyntaxKind};

use crate::lexed::Lexed;
use crate::parse::{SyntaxRules, Trivia};
use crate::parser::Parser;
use crate::reparse::{Grammar, Language};
use crate::token_set::TokenSet;

const fn kind(local: u16) -> SyntaxKind {
    SyntaxKind::new(LanguageId::new(9), local)
}
pub(crate) const NUM: SyntaxKind = kind(1);
pub(crate) const NAME: SyntaxKind = kind(2);
pub(crate) const LET: SyntaxKind = kind(3);
pub(crate) const EQ: SyntaxKind = kind(4);
pub(crate) const SEMI: SyntaxKind = kind(5);
pub(crate) const PLUS: SyntaxKind = kind(6);
pub(crate) const GT: SyntaxKind = kind(7);
pub(crate) const LPAREN: SyntaxKind = kind(8);
pub(crate) const RPAREN: SyntaxKind = kind(9);
pub(crate) const SPACE: SyntaxKind = kind(10);
pub(crate) const COMMENT: SyntaxKind = kind(11);
pub(crate) const JUNK: SyntaxKind = kind(12);
pub(crate) const SHR: SyntaxKind = kind(13);
pub(crate) const LBRACE: SyntaxKind = kind(14);
pub(crate) const RBRACE: SyntaxKind = kind(15);
pub(crate) const LBRACK: SyntaxKind = kind(16);
pub(crate) const RBRACK: SyntaxKind = kind(17);
pub(crate) const FILE: SyntaxKind = kind(256);
pub(crate) const LET_STMT: SyntaxKind = kind(257);
pub(crate) const EXPR_STMT: SyntaxKind = kind(258);
pub(crate) const BINARY: SyntaxKind = kind(259);
pub(crate) const LITERAL: SyntaxKind = kind(260);
pub(crate) const NAME_REF: SyntaxKind = kind(261);
pub(crate) const CAST: SyntaxKind = kind(262);
pub(crate) const PAREN: SyntaxKind = kind(263);
pub(crate) const BLOCK: SyntaxKind = kind(264);

pub(crate) fn name(kind: SyntaxKind) -> String {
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

pub(crate) fn lex(text: &str) -> Lexed<'_> {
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

pub(crate) struct Rules;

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

pub(crate) const STMT_START: TokenSet = TokenSet::new(&[LET, NUM, NAME, LPAREN, LBRACE]);

pub(crate) fn file(p: &mut Parser<'_>) {
    while !p.at_end() {
        if p.at_set(STMT_START) {
            stmt(p);
        } else {
            p.err_recover("toy.expected-statement", STMT_START);
        }
    }
}

pub(crate) fn stmt(p: &mut Parser<'_>) {
    let m = p.start();
    if p.at(LBRACE) {
        block(p);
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

/// A block's brackets and statements, inside its node: also how a block is parsed again.
pub(crate) fn block(p: &mut Parser<'_>) {
    let block = p.open(LBRACE);
    while !p.at_close(&block) {
        if p.at_set(STMT_START) {
            stmt(p);
        } else {
            p.err_recover("toy.expected-statement", STMT_START);
        }
    }
    p.close(block, RBRACE);
}

pub(crate) fn expr(p: &mut Parser<'_>) {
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

pub(crate) fn term(p: &mut Parser<'_>) -> Option<crate::CompletedMarker> {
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

impl Language for Rules {
    fn lex<'a>(&self, text: &'a str) -> Lexed<'a> {
        lex(text)
    }

    fn root(&self) -> SyntaxKind {
        FILE
    }

    fn grammar(&self) -> Grammar {
        file
    }

    fn reparser(&self, kind: SyntaxKind) -> Option<Grammar> {
        (kind == BLOCK).then_some(block as Grammar)
    }

    fn relex_token(&self, kind: SyntaxKind, old: &str, new: &str) -> bool {
        let blank = |text: &str| text.matches('\n').count() >= 2;
        match kind {
            NUM | NAME | COMMENT => true,
            // A blank line decides whether the comments above a `let` belong to it.
            SPACE => blank(old) == blank(new),
            _ => false,
        }
    }
}
