//! The parser of `.properties` files, read as `java.util.Properties` reads them: a property a
//! line, `#` and `!` starting comments, a key ending at the first `=`, `:` or white space not
//! escaped, and a line ending in an odd number of `\` continuing on the next.
//!
//! [`parse`] reads a whole file into a lossless tree; [`unescape`] gives the key or value a
//! token stands for.

mod lexer;

pub use lexer::lex;

use devforge_parser_kit::{Grammar, Language, Lexed, Parse, Parser, SyntaxRules};
use devforge_properties_syntax::kinds::{
    COLON, COMMENT, EQ, FILE, KEY, NEWLINE, PROPERTY, VALUE, WHITESPACE,
};
use devforge_syntax::SyntaxKind;

/// `.properties` files for the parser kit.
#[derive(Debug, Clone, Copy, Default)]
pub struct Properties;

/// Parses a `.properties` file.
pub fn parse(text: &str) -> Parse {
    devforge_parser_kit::parse_text(&Properties, text)
}

impl SyntaxRules for Properties {
    fn is_trivia(&self, kind: SyntaxKind) -> bool {
        kind == WHITESPACE || kind == COMMENT
    }
}

impl Language for Properties {
    /// Whether text is a key or a value depends on what came before it on its line, so no
    /// token is lexed again on its own after an edit: the file is parsed again.
    fn lex<'a>(&self, text: &'a str) -> Lexed<'a> {
        lexer::lex(text)
    }

    fn root(&self) -> SyntaxKind {
        FILE
    }

    fn grammar(&self) -> Grammar {
        file
    }
}

fn file(p: &mut Parser<'_>) {
    while !p.at_end() {
        if p.at(NEWLINE) {
            p.bump(NEWLINE);
            continue;
        }
        let m = p.start();
        p.eat(KEY);
        if !p.eat(EQ) {
            p.eat(COLON);
        }
        p.eat(VALUE);
        m.complete(p, PROPERTY);
    }
}

/// The key or value `raw` stands for: continued lines joined (the next line's leading white
/// space dropped) and escapes read (`\t`, `\n`, `\r`, `\f`, `\uXXXX`, and `\` before any other
/// character standing for it). A malformed `\u` is kept as written.
pub fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\r' | '\n') => {
                // `\r\n` is one line break; the next line's indentation is not part of it.
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                while chars
                    .peek()
                    .is_some_and(|c| matches!(c, ' ' | '\t' | '\u{c}'))
                {
                    chars.next();
                }
            }
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('f') => out.push('\u{c}'),
            Some('u') => {
                let hex: String = chars.clone().take(4).collect();
                match u32::from_str_radix(&hex, 16)
                    .ok()
                    .filter(|_| hex.len() == 4)
                {
                    Some(code) => {
                        out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        for _ in 0..4 {
                            chars.next();
                        }
                    }
                    None => out.push_str("\\u"),
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
