//! The XML parser.
//!
//! [`Xml`] is XML as the parser kit runs it: its lexer, its grammar and its trivia (white space
//! between markup, and comments). [`parse`] reads a whole document into a lossless tree. It
//! never gives up: a tag left open, an end tag that closes nothing, a value without quotes are
//! reported and read past. It does not check names against the XML grammar, resolve entities
//! or read a DTD; what may stand where (one root element, no text outside it, attributes once)
//! is for the tree's readers to check.

mod grammar;
mod lexer;

pub use lexer::lex;

use devforge_parser_kit::{Grammar, Language, Lexed, Parse, SyntaxRules};
use devforge_syntax::SyntaxKind;
use devforge_xml_syntax::kinds::{COMMENT, DOCUMENT, WHITESPACE};

/// XML for the parser kit.
#[derive(Debug, Clone, Copy, Default)]
pub struct Xml;

/// Parses an XML document.
pub fn parse(text: &str) -> Parse {
    devforge_parser_kit::parse_text(&Xml, text)
}

impl SyntaxRules for Xml {
    fn is_trivia(&self, kind: SyntaxKind) -> bool {
        kind == WHITESPACE || kind == COMMENT
    }
}

impl Language for Xml {
    /// A token lexes by whether it stands inside a tag, so no token is lexed again on its own
    /// after an edit: the document is parsed again.
    fn lex<'a>(&self, text: &'a str) -> Lexed<'a> {
        lexer::lex(text)
    }

    fn root(&self) -> SyntaxKind {
        DOCUMENT
    }

    fn grammar(&self) -> Grammar {
        grammar::document
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
