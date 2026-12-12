//! The YAML parser.
//!
//! [`Yaml`] is YAML as the parser kit runs it: its lexer, its grammar, its trivia (white space
//! and comments) and its brackets. [`parse`] reads a whole stream into a lossless tree. It
//! never gives up: a line indented where nothing takes it, a flow collection left open, a
//! string without its closing quote are reported and read past. It reads the structure of
//! YAML 1.2; what a scalar means (a number, a date) is for the tree's readers.

mod grammar;
mod lexer;

pub use lexer::lex;

use devforge_parser_kit::{Grammar, Language, Lexed, Parse, SyntaxRules};
use devforge_syntax::SyntaxKind;
use devforge_yaml_syntax::kinds::{
    COMMENT, L_BRACK, L_CURLY, R_BRACK, R_CURLY, STREAM, WHITESPACE,
};

/// YAML for the parser kit.
#[derive(Debug, Clone, Copy, Default)]
pub struct Yaml;

/// Parses a YAML stream.
pub fn parse(text: &str) -> Parse {
    devforge_parser_kit::parse_text(&Yaml, text)
}

impl SyntaxRules for Yaml {
    fn is_trivia(&self, kind: SyntaxKind) -> bool {
        kind == WHITESPACE || kind == COMMENT
    }

    fn brackets(&self) -> &[(SyntaxKind, SyntaxKind)] {
        &[(L_BRACK, R_BRACK), (L_CURLY, R_CURLY)]
    }
}

impl Language for Yaml {
    /// A token lexes by the line and the collections it is in, so no token is lexed again on
    /// its own after an edit: the stream is parsed again.
    fn lex<'a>(&self, text: &'a str) -> Lexed<'a> {
        lexer::lex(text)
    }

    fn root(&self) -> SyntaxKind {
        STREAM
    }

    fn grammar(&self) -> Grammar {
        grammar::stream
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
