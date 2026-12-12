//! The JSON parser.
//!
//! [`Json`] is JSON as the parser kit runs it. [`parse`] reads a whole file into a lossless
//! tree and never gives up: a missing comma or colon, a bracket left open, a stray word are
//! reported and read past. It accepts comments and a comma before a closing bracket without
//! a word; whether a file may have them is for the tree's readers to say.

mod grammar;
mod lexer;

pub use lexer::lex;

use devforge_json_syntax::kinds::{COMMENT, FILE, L_BRACK, L_CURLY, R_BRACK, R_CURLY, WHITESPACE};
use devforge_parser_kit::{Grammar, Language, Lexed, Parse, SyntaxRules};
use devforge_syntax::SyntaxKind;

/// JSON for the parser kit.
#[derive(Debug, Clone, Copy, Default)]
pub struct Json;

/// Parses JSON text.
pub fn parse(text: &str) -> Parse {
    devforge_parser_kit::parse_text(&Json, text)
}

impl SyntaxRules for Json {
    fn is_trivia(&self, kind: SyntaxKind) -> bool {
        kind == WHITESPACE || kind == COMMENT
    }

    fn brackets(&self) -> &[(SyntaxKind, SyntaxKind)] {
        &[(L_CURLY, R_CURLY), (L_BRACK, R_BRACK)]
    }
}

impl Language for Json {
    fn lex<'a>(&self, text: &'a str) -> Lexed<'a> {
        lexer::lex(text)
    }

    fn root(&self) -> SyntaxKind {
        FILE
    }

    fn grammar(&self) -> Grammar {
        grammar::file
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
