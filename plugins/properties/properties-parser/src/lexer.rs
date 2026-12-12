//! The lexer of `.properties` files. A line is white space, then a comment, or a key, a
//! separator and a value; a line break ends it unless a key or value continues past it.

use devforge_parser_kit::Lexed;
use devforge_properties_syntax::kinds::{COLON, COMMENT, EQ, KEY, NEWLINE, VALUE, WHITESPACE};

/// Cuts a `.properties` file into tokens, trivia included.
pub fn lex(text: &str) -> Lexed<'_> {
    let mut lexer = Lexer {
        text,
        pos: 0,
        lexed: Lexed::new(text),
    };
    while lexer.pos < text.len() {
        lexer.line();
    }
    lexer.lexed
}

struct Lexer<'a> {
    text: &'a str,
    pos: usize,
    lexed: Lexed<'a>,
}

fn is_blank(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{c}')
}

impl Lexer<'_> {
    fn rest(&self) -> &str {
        &self.text[self.pos..]
    }

    fn push(&mut self, kind: devforge_syntax::SyntaxKind, end: usize) {
        if end > self.pos {
            self.lexed.push(kind, end - self.pos);
            self.pos = end;
        }
    }

    /// White space within the line, from here.
    fn blanks(&mut self) {
        let len = self
            .rest()
            .find(|c| !is_blank(c))
            .unwrap_or(self.rest().len());
        self.push(WHITESPACE, self.pos + len);
    }

    /// One line, with its line break.
    fn line(&mut self) {
        self.blanks();
        match self.rest().chars().next() {
            None => return,
            Some('\r' | '\n') => {}
            Some('#' | '!') => {
                let len = self.rest().find(['\r', '\n']).unwrap_or(self.rest().len());
                self.push(COMMENT, self.pos + len);
            }
            Some(_) => self.property(),
        }
        let rest = self.rest();
        let len = if rest.starts_with("\r\n") {
            2
        } else if rest.starts_with(['\r', '\n']) {
            1
        } else {
            0
        };
        self.push(NEWLINE, self.pos + len);
    }

    fn property(&mut self) {
        let key = self.logical(|c| c == '=' || c == ':' || is_blank(c));
        self.token(KEY, key);
        self.blanks();
        match self.rest().chars().next() {
            Some('=') => self.push(EQ, self.pos + 1),
            Some(':') => self.push(COLON, self.pos + 1),
            _ => {}
        }
        self.blanks();
        let value = self.logical(|_| false);
        self.token(VALUE, value);
    }

    fn token(&mut self, kind: devforge_syntax::SyntaxKind, end: usize) {
        if end <= self.pos {
            return;
        }
        let bad = malformed_unicode(&self.text[self.pos..end]);
        self.push(kind, end);
        if bad {
            self.lexed.error("properties.bad-unicode-escape");
        }
    }

    /// Where a key or value from here ends: at the end of its line, or before a character
    /// `stop` takes that is not escaped; a `\` at the end of a line continues it on the next,
    /// whose leading white space is part of it.
    fn logical(&self, stop: impl Fn(char) -> bool) -> usize {
        let rest = self.rest();
        let mut chars = rest.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            match c {
                '\r' | '\n' => return self.pos + at,
                '\\' => match chars.next() {
                    Some((_, '\r')) => {
                        if chars.peek().is_some_and(|&(_, c)| c == '\n') {
                            chars.next();
                        }
                        while chars.peek().is_some_and(|&(_, c)| is_blank(c)) {
                            chars.next();
                        }
                    }
                    Some((_, '\n')) => {
                        while chars.peek().is_some_and(|&(_, c)| is_blank(c)) {
                            chars.next();
                        }
                    }
                    Some(_) => {}
                    None => return self.text.len(),
                },
                c if stop(c) => return self.pos + at,
                _ => {}
            }
        }
        self.text.len()
    }
}

/// Whether `raw` holds a `\u` that is not followed by four hexadecimal digits.
fn malformed_unicode(raw: &str) -> bool {
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('u') => {
                    let hex: String = chars.clone().take(4).collect();
                    if hex.len() < 4 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                        return true;
                    }
                }
                Some(_) => {}
                None => return false,
            }
        }
    }
    false
}

#[cfg(test)]
#[path = "lexer_test.rs"]
mod tests;
