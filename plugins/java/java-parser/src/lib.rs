//! The Java parser.
//!
//! [`Java`] is Java as the parser kit runs it: its lexer, its grammar, which tokens are
//! trivia, which comments belong to the declaration below them, and its brackets. [`parse`]
//! parses a whole file; `devforge_parser_kit::reparse` brings a parse up to date after an
//! edit.

mod grammar;

use devforge_java_syntax::CONTEXTUAL_KEYWORDS;
use devforge_java_syntax::kinds::*;
use devforge_parser_kit::{Grammar, Language, Lexed, Parse, SyntaxRules, Trivia};
use devforge_syntax::SyntaxKind;

/// Java for the parser kit.
#[derive(Debug, Clone, Copy, Default)]
pub struct Java;

/// Parses a Java file.
pub fn parse(text: &str) -> Parse {
    devforge_parser_kit::parse_text(&Java, text)
}

/// Declarations that take the comments written right above them.
const DECLARATIONS: &[SyntaxKind] = &[
    PACKAGE_DECL,
    IMPORT_DECL,
    MODULE_DECL,
    CLASS_DECL,
    INTERFACE_DECL,
    ENUM_DECL,
    RECORD_DECL,
    ANNOTATION_TYPE_DECL,
    FIELD_DECL,
    METHOD_DECL,
    CONSTRUCTOR_DECL,
    COMPACT_CONSTRUCTOR_DECL,
    INITIALIZER_BLOCK,
    ENUM_CONSTANT,
    RECORD_COMPONENT,
];

fn is_comment(kind: SyntaxKind) -> bool {
    kind == LINE_COMMENT || kind == BLOCK_COMMENT || kind == DOC_COMMENT
}

fn has_blank_line(text: &str) -> bool {
    text.matches('\n').count() >= 2
}

impl SyntaxRules for Java {
    fn is_trivia(&self, kind: SyntaxKind) -> bool {
        kind == WHITESPACE || is_comment(kind)
    }

    /// A declaration takes the comments above it, up to a blank line.
    fn attached_trivia(&self, kind: SyntaxKind, trivia: &[Trivia<'_>]) -> usize {
        if !DECLARATIONS.contains(&kind) {
            return 0;
        }
        let mut attached = 0;
        for (n, one) in trivia.iter().enumerate().rev() {
            if is_comment(one.kind) {
                attached = trivia.len() - n;
            } else if has_blank_line(one.text) {
                break;
            }
        }
        attached
    }

    fn brackets(&self) -> &[(SyntaxKind, SyntaxKind)] {
        &[(L_PAREN, R_PAREN), (L_CURLY, R_CURLY), (L_BRACK, R_BRACK)]
    }
}

impl Language for Java {
    fn lex<'a>(&self, text: &'a str) -> Lexed<'a> {
        devforge_java_lexer::lex(text)
    }

    fn root(&self) -> SyntaxKind {
        SOURCE_FILE
    }

    fn grammar(&self) -> Grammar {
        grammar::source_file
    }

    /// Blocks (bodies of methods, initializers, lambdas and the like), class and enum bodies
    /// and switch blocks parse the same wherever they are: typing inside one parses only it.
    fn reparser(&self, kind: SyntaxKind) -> Option<Grammar> {
        match kind {
            BLOCK => Some(grammar::block_contents),
            CLASS_BODY => Some(grammar::class_body_contents),
            ENUM_BODY => Some(grammar::enum_body_contents),
            SWITCH_BLOCK => Some(grammar::switch_block_contents),
            _ => None,
        }
    }

    fn relex_token(&self, kind: SyntaxKind, old: &str, new: &str) -> bool {
        // A name that is, or becomes, a word the parser turns into a keyword moves the tree.
        let contextual = |text: &str| CONTEXTUAL_KEYWORDS.contains(&text) || text == "non";
        match kind {
            IDENT => !contextual(old) && !contextual(new),
            INT_LITERAL | LONG_LITERAL | FLOAT_LITERAL | DOUBLE_LITERAL | CHAR_LITERAL
            | STRING_LITERAL | TEXT_BLOCK | LINE_COMMENT | BLOCK_COMMENT | DOC_COMMENT => true,
            // A blank line decides whether comments belong to the declaration below.
            WHITESPACE => has_blank_line(old) == has_blank_line(new),
            _ => false,
        }
    }
}

#[doc(hidden)]
pub mod fuzzing;

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
