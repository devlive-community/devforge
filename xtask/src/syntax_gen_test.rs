use super::{Config, plural, render_kinds, render_nodes, screaming};
use crate::ungrammar;

const GRAMMAR: &str = "\
File = Item*
Item = Fn | Use
Fn = 'pub'? 'fn' name:Name '(' (Param (',' Param)*)? ')' Block
Use = 'use' Name ';'
Param = Name ':' type:Name
Block = '{' Stmt* '}'
Stmt = Binary ';'
Binary = lhs:Name op:('+' | '>>') rhs:Name
Name = 'ident'
";

fn config() -> Config {
    toml::from_str(
        "language = 3\ngrammar = \"t.ungram\"\nkinds = \"k.rs\"\nnodes = \"n.rs\"\n\
         kinds-module = \"super::kinds\"\ntokens = [\"ident\", \"whitespace\"]",
    )
    .expect("config")
}

#[test]
fn names_kinds_and_fields() {
    assert_eq!(screaming("ClassDecl"), "CLASS_DECL");
    assert_eq!(plural("param"), "params");
    assert_eq!(plural("class"), "classes");
    assert_eq!(plural("entry"), "entries");
    assert_eq!(plural("key"), "keys");
}

#[test]
fn numbers_tokens_then_nodes() {
    let grammar = ungrammar::parse(GRAMMAR).expect("grammar");
    let kinds = render_kinds(&config(), &grammar).expect("kinds");
    for line in [
        "pub const LANGUAGE: LanguageId = LanguageId::new(3);",
        "pub const IDENT: SyntaxKind = kind(0);",
        "pub const WHITESPACE: SyntaxKind = kind(1);",
        "pub const L_PAREN: SyntaxKind = kind(2);",
        "pub const PUB_KW: SyntaxKind = kind(",
        "pub const FILE: SyntaxKind = kind(256);",
        "pub const FN: SyntaxKind = kind(257);",
        "        SHR => \">>\",",
        "        \"fn\" => FN_KW,",
        "        \";\" => SEMICOLON,",
    ] {
        assert!(kinds.contains(line), "missing {line:?}:\n{kinds}");
    }
    // A choice between nodes has no kind of its own.
    assert!(!kinds.contains("pub const ITEM"));
}

#[test]
fn gives_nodes_accessors() {
    let grammar = ungrammar::parse(GRAMMAR).expect("grammar");
    let nodes = render_nodes(&config(), &grammar).expect("nodes");
    for text in [
        "pub enum Item {\n    Fn(Fn),\n    Use(Use),\n}",
        "pub fn items(&self) -> AstChildren<Item>",
        "pub fn pub_kw_token(&self) -> Option<SyntaxToken>",
        "pub fn name(&self) -> Option<Name> {\n        support::child(&self.syntax)",
        "pub fn params(&self) -> AstChildren<Param>",
        "pub fn r#type(&self) -> Option<Name> {\n        support::nth_child(&self.syntax, 1)",
        "pub fn rhs(&self) -> Option<Name> {\n        support::nth_child(&self.syntax, 1)",
        "pub fn op(&self) -> Option<SyntaxToken> {\n        support::token_in(&self.syntax, &[PLUS, SHR])",
        "use super::kinds::*;",
    ] {
        assert!(nodes.contains(text), "missing {text:?}:\n{nodes}");
    }
}

#[test]
fn refuses_what_it_cannot_name() {
    let clash = ungrammar::parse("A = x:B x:C\nB = 'b'\nC = 'c'").expect("grammar");
    assert_eq!(
        render_nodes(&config(), &clash).expect_err("clash"),
        "`A`: two different children named `x`"
    );
    let odd = ungrammar::parse("A = '¤'").expect("grammar");
    assert_eq!(
        render_kinds(&config(), &odd).expect_err("punctuation"),
        "no kind name for the punctuation \"¤\""
    );
}
