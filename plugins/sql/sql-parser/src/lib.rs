//! The parser of SQL scripts, for every database alike: it never says that a statement is
//! wrong, only that a string, a comment or a bracket is not closed. What it finds is what an
//! editor asks about: the statements, the tables and columns they create, the tables they use
//! and under which name, and the queries inside queries.

mod dialect;
mod grammar;
mod lexer;
mod words;

pub use dialect::Dialect;
pub use lexer::lex;
pub use words::is_reserved;

use devforge_parser_kit::{Grammar, Language, Lexed, Parse, SyntaxRules};
use devforge_sql_syntax::SyntaxKind;
use devforge_sql_syntax::kinds::{COMMENT, L_PAREN, R_PAREN, SCRIPT, WHITESPACE};

/// SQL for the parser kit.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sql {
    pub dialect: Dialect,
}

/// Parses a script written for `dialect`.
pub fn parse(text: &str, dialect: Dialect) -> Parse {
    devforge_parser_kit::parse_text(&Sql { dialect }, text)
}

impl SyntaxRules for Sql {
    fn is_trivia(&self, kind: SyntaxKind) -> bool {
        kind == WHITESPACE || kind == COMMENT
    }

    fn brackets(&self) -> &[(SyntaxKind, SyntaxKind)] {
        &[(L_PAREN, R_PAREN)]
    }
}

impl Language for Sql {
    /// Where a statement ends depends on what came before it, so no token is lexed again on
    /// its own after an edit: the script is parsed again.
    fn lex<'a>(&self, text: &'a str) -> Lexed<'a> {
        lexer::lex(text, self.dialect)
    }

    fn root(&self) -> SyntaxKind {
        SCRIPT
    }

    fn grammar(&self) -> Grammar {
        grammar::script
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
