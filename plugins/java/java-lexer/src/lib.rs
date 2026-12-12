//! The Java lexer.
//!
//! - Unicode escapes are read as the characters they stand for before anything else, as the
//!   JLS says: `\u0063lass` is the keyword `class`, and `\u000a` ends a line comment. Tokens
//!   keep their raw text, so the tree stays lossless.
//! - Words that are keywords only in some places (`record`, `var`, `yield`…) are names here;
//!   the parser turns them into keywords where they act as one. `>` is always a token of its
//!   own, so that `List<List<String>>` closes twice; the parser joins `>>`, `>>>` and `>=`.
//! - Every literal form is read: numbers with underscores, hexadecimal floats, binary, octal;
//!   characters, strings and text blocks with their escapes. Whether a number fits its type is
//!   for the semantic layer.
//! - Broken input still makes tokens: a string runs to the end of its line, an unclosed text
//!   block stops before the next line that looks like a declaration, an unclosed comment runs
//!   to the end; each with an error.
//!
//! Every token lexes the same wherever it stands, so any token boundary is a place to start
//! lexing again after an edit.

mod cursor;

use devforge_java_syntax::kinds::{self, *};
use devforge_java_syntax::{CONTEXTUAL_KEYWORDS, SyntaxKind};
use devforge_parser_kit::Lexed;

use crate::cursor::Cursor;

/// Cuts Java source into tokens, trivia included.
pub fn lex(text: &str) -> Lexed<'_> {
    let mut lexer = Lexer {
        text,
        cursor: Cursor::start(),
        start: 0,
        lexed: Lexed::new(text),
        problems: Vec::new(),
    };
    while lexer.peek(0).is_some() {
        lexer.token();
    }
    lexer.lexed
}

/// Lines starting with one of these end an unclosed text block before them.
const DECLARATION_STARTS: &[&str] = &[
    "public ",
    "protected ",
    "private ",
    "static ",
    "abstract ",
    "final ",
    "class ",
    "interface ",
    "enum ",
    "record ",
    "import ",
    "package ",
    "@Override",
    "void ",
];

struct Lexer<'a> {
    text: &'a str,
    cursor: Cursor,
    /// Where the current token starts.
    start: usize,
    lexed: Lexed<'a>,
    /// The current token's problems.
    problems: Vec<&'static str>,
}

fn is_line_end(c: char) -> bool {
    c == '\n' || c == '\r'
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic()
        || c == '_'
        || c == '$'
        || matches!(c, '\u{a2}'..='\u{a5}' | '\u{20a0}'..='\u{20cf}')
}

fn is_ident_part(c: char) -> bool {
    is_ident_start(c) || c.is_alphanumeric() || matches!(c, '\u{300}'..='\u{36f}')
}

impl Lexer<'_> {
    /// The character `n` places ahead.
    fn peek(&self, n: usize) -> Option<char> {
        let mut cursor = self.cursor;
        for _ in 0..n {
            cursor = cursor.read(self.text)?.1;
        }
        cursor.read(self.text).map(|(read, _)| read.c)
    }

    fn bump(&mut self) -> Option<char> {
        let (read, next) = self.cursor.read(self.text)?;
        if read.bad_escape {
            self.problem("java.lex.bad-unicode-escape");
        }
        self.cursor = next;
        Some(read.c)
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek(0) == Some(c) {
            self.bump();
            true
        } else {
            false
        }
    }

    /// Consumes characters while `keep` holds; how many.
    fn eat_while(&mut self, keep: impl Fn(char) -> bool) -> usize {
        let mut count = 0;
        while self.peek(0).is_some_and(&keep) {
            self.bump();
            count += 1;
        }
        count
    }

    fn problem(&mut self, code: &'static str) {
        if !self.problems.contains(&code) {
            self.problems.push(code);
        }
    }

    fn token(&mut self) {
        self.start = self.cursor.at;
        let Some(c) = self.bump() else { return };
        let kind = match c {
            ' ' | '\t' | '\x0c' | '\n' | '\r' => {
                self.eat_while(|c| matches!(c, ' ' | '\t' | '\x0c' | '\n' | '\r'));
                WHITESPACE
            }
            '/' if self.peek(0) == Some('/') => {
                self.eat_while(|c| !is_line_end(c));
                LINE_COMMENT
            }
            '/' if self.peek(0) == Some('*') => self.block_comment(),
            '"' if self.peek(0) == Some('"') && self.peek(1) == Some('"') => self.text_block(),
            '"' => self.string(),
            '\'' => self.char_literal(),
            '0'..='9' => self.number(c),
            '.' if self.peek(0).is_some_and(|c| c.is_ascii_digit()) => self.number(c),
            c if is_ident_start(c) => self.word(),
            c => self.punctuation(c),
        };
        self.lexed.push(kind, self.cursor.at - self.start);
        for code in self.problems.drain(..) {
            self.lexed.error(code);
        }
    }

    fn block_comment(&mut self) -> SyntaxKind {
        self.bump();
        // `/**/` is an empty comment, not a doc comment.
        let doc = self.peek(0) == Some('*') && self.peek(1) != Some('/');
        loop {
            match self.bump() {
                None => {
                    self.problem("java.lex.unterminated-comment");
                    break;
                }
                Some('*') if self.eat('/') => break,
                Some(_) => {}
            }
        }
        if doc { DOC_COMMENT } else { BLOCK_COMMENT }
    }

    fn word(&mut self) -> SyntaxKind {
        self.eat_while(is_ident_part);
        let raw = &self.text[self.start..self.cursor.at];
        let decoded: String;
        let word = if raw.contains('\\') {
            let mut cursor = Cursor::start();
            let mut out = String::new();
            while let Some((read, next)) = cursor.read(raw) {
                out.push(read.c);
                cursor = next;
            }
            decoded = out;
            decoded.as_str()
        } else {
            raw
        };
        match kinds::keyword(word) {
            Some(kind) if !CONTEXTUAL_KEYWORDS.contains(&word) => kind,
            _ => IDENT,
        }
    }

    /// After a `\` in a character, string or text block.
    fn escape(&mut self, text_block: bool) {
        match self.peek(0) {
            Some('b' | 's' | 't' | 'n' | 'f' | 'r' | '"' | '\'' | '\\') => {
                self.bump();
            }
            Some(first @ '0'..='7') => {
                self.bump();
                let more = if first <= '3' { 2 } else { 1 };
                for _ in 0..more {
                    if !self.peek(0).is_some_and(|c| ('0'..='7').contains(&c)) {
                        break;
                    }
                    self.bump();
                }
            }
            // A line ending in a text block joins the next line.
            Some('\n') if text_block => {
                self.bump();
            }
            Some('\r') if text_block => {
                self.bump();
                self.eat('\n');
            }
            _ => self.problem("java.lex.bad-escape"),
        }
    }

    fn char_literal(&mut self) -> SyntaxKind {
        let mut count = 0;
        loop {
            match self.peek(0) {
                None => {
                    self.problem("java.lex.unterminated-char");
                    break;
                }
                Some(c) if is_line_end(c) => {
                    self.problem("java.lex.unterminated-char");
                    break;
                }
                Some('\'') => {
                    self.bump();
                    if count == 0 {
                        self.problem("java.lex.empty-char");
                    }
                    break;
                }
                Some('\\') => {
                    self.bump();
                    self.escape(false);
                    count += 1;
                }
                Some(_) => {
                    self.bump();
                    count += 1;
                }
            }
        }
        if count > 1 {
            self.problem("java.lex.char-too-long");
        }
        CHAR_LITERAL
    }

    fn string(&mut self) -> SyntaxKind {
        loop {
            match self.peek(0) {
                None => {
                    self.problem("java.lex.unterminated-string");
                    break;
                }
                Some(c) if is_line_end(c) => {
                    self.problem("java.lex.unterminated-string");
                    break;
                }
                Some('"') => {
                    self.bump();
                    break;
                }
                Some('\\') => {
                    self.bump();
                    self.escape(false);
                }
                Some(_) => {
                    self.bump();
                }
            }
        }
        STRING_LITERAL
    }

    fn text_block(&mut self) -> SyntaxKind {
        self.bump();
        self.bump();
        self.eat_while(|c| matches!(c, ' ' | '\t' | '\x0c'));
        match self.peek(0) {
            Some('\r') => {
                self.bump();
                self.eat('\n');
            }
            Some('\n') => {
                self.bump();
            }
            _ => self.problem("java.lex.text-block-opening"),
        }
        let mut lines = vec![self.cursor];
        loop {
            match self.peek(0) {
                None => {
                    self.problem("java.lex.unterminated-text-block");
                    // Stop before the first line that looks like a declaration, so that one
                    // unclosed block does not swallow the rest of the file.
                    let cut = lines.iter().skip(1).find(|line| {
                        let rest = self.text[line.at..].trim_start_matches([' ', '\t']);
                        DECLARATION_STARTS
                            .iter()
                            .any(|start| rest.starts_with(start))
                    });
                    if let Some(&line) = cut {
                        self.cursor = line;
                    }
                    break;
                }
                Some('"') if self.peek(1) == Some('"') && self.peek(2) == Some('"') => {
                    self.bump();
                    self.bump();
                    self.bump();
                    break;
                }
                Some('\\') => {
                    self.bump();
                    self.escape(true);
                }
                Some('\r') => {
                    self.bump();
                    self.eat('\n');
                    lines.push(self.cursor);
                }
                Some('\n') => {
                    self.bump();
                    lines.push(self.cursor);
                }
                Some(_) => {
                    self.bump();
                }
            }
        }
        TEXT_BLOCK
    }

    fn number(&mut self, first: char) -> SyntaxKind {
        let digits = |c: char| c.is_ascii_digit() || c == '_';
        let hex = |c: char| c.is_ascii_hexdigit() || c == '_';
        let mut float = false;
        let mut malformed = false;
        if first == '0' && matches!(self.peek(0), Some('x' | 'X')) {
            self.bump();
            let mut count = self.eat_while(hex);
            if self.eat('.') {
                float = true;
                count += self.eat_while(hex);
            }
            if matches!(self.peek(0), Some('p' | 'P')) {
                float = true;
                malformed |= !self.exponent();
            } else if float {
                malformed = true;
            }
            malformed |= count == 0;
        } else if first == '0' && matches!(self.peek(0), Some('b' | 'B')) {
            self.bump();
            malformed |= self.eat_while(|c| c == '0' || c == '1' || c == '_') == 0;
        } else {
            if first == '.' {
                float = true;
                self.eat_while(digits);
            } else {
                self.eat_while(digits);
                if self.peek(0) == Some('.') && self.peek(1) != Some('.') {
                    self.bump();
                    float = true;
                    self.eat_while(digits);
                }
            }
            if matches!(self.peek(0), Some('e' | 'E')) {
                float = true;
                malformed |= !self.exponent();
            }
        }
        let kind = match self.peek(0) {
            Some('l' | 'L') if !float => {
                self.bump();
                LONG_LITERAL
            }
            Some('f' | 'F') => {
                self.bump();
                FLOAT_LITERAL
            }
            Some('d' | 'D') => {
                self.bump();
                DOUBLE_LITERAL
            }
            _ if float => DOUBLE_LITERAL,
            _ => INT_LITERAL,
        };
        // `123abc` is one broken number rather than a number and a name.
        if self.eat_while(is_ident_part) > 0 {
            malformed = true;
        }
        if malformed {
            self.problem("java.lex.malformed-number");
        }
        kind
    }

    /// After a number's `e` or `p`: an optional sign and digits. False without digits.
    fn exponent(&mut self) -> bool {
        self.bump();
        if !self.eat('+') {
            self.eat('-');
        }
        self.eat_while(|c| c.is_ascii_digit() || c == '_') > 0
    }

    fn punctuation(&mut self, first: char) -> SyntaxKind {
        let mut spelled = String::from(first);
        let mut best = None;
        for n in 0..4 {
            if let Some(kind) = kinds::punctuation(&spelled)
                // The parser joins `>`s, so `>>` and `>=` close two type argument lists.
                && (first != '>' || spelled.len() == 1)
            {
                best = Some((kind, n));
            }
            match self.peek(n) {
                Some(c) => spelled.push(c),
                None => break,
            }
        }
        match best {
            Some((kind, extra)) => {
                for _ in 0..extra {
                    self.bump();
                }
                kind
            }
            None => {
                self.problem("java.lex.unknown-character");
                UNKNOWN
            }
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
