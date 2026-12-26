//! The tokens of a C# file.

use devforge_classes::{Lexed, Span, Token, TokenKind};

/// Signs of more than a character, the longest first. `>>` is two: generic types end so.
const SIGNS: &[&str] = &[
    "??=", "<<=", "?.", "=>", "==", "!=", "<=", ">=", "&&", "||", "??", "++", "--", "+=", "-=",
    "*=", "/=", "%=", "&=", "|=", "^=", "->", "::", "<<", "..",
];

/// How deep strings in the holes of strings are followed.
const DEPTH: usize = 8;

fn named(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

struct Lexer<'t> {
    text: &'t str,
    at: usize,
    out: Lexed,
}

impl<'t> Lexer<'t> {
    fn rest(&self) -> &'t str {
        &self.text[self.at..]
    }

    fn take(&mut self, kind: TokenKind, end: usize) {
        let span = Span::new(self.at, end);
        if span.start < span.end {
            self.out.tokens.push(Token { kind, span });
        }
        self.at = end;
    }

    /// Where the line ends, without its end.
    fn line(&self) -> usize {
        let line = self.rest().split('\n').next().unwrap_or_default();
        self.at + line.trim_end().len()
    }

    /// `#if DEBUG`, `#region Shop`; what follows `#else` is left out, as if it were not true.
    fn directive(&mut self) {
        let end = self.line();
        let words = self.rest()[1..end - self.at].trim_start();
        let word = words.split_whitespace().next().unwrap_or_default();
        self.out.extra.push((Span::new(self.at, end), "annotation"));
        self.at = end;
        if !matches!(word, "else" | "elif") {
            return;
        }
        let mut depth = 0;
        let mut skipped = end;
        for line in self.text[end..].split_inclusive('\n') {
            let inner = line.trim_start().strip_prefix('#').map(str::trim_start);
            match inner.and_then(|inner| inner.split_whitespace().next()) {
                Some("if") => depth += 1,
                Some("endif") if depth == 0 => break,
                Some("endif") => depth -= 1,
                _ => {}
            }
            skipped += line.len();
        }
        let span = Span::new(end, skipped);
        self.out.extra.push((span, "unused"));
        self.at = skipped;
    }

    /// The signs before a string's first quote: how many `$`, and whether there is an `@`.
    fn string_start(&self) -> Option<(usize, bool, usize)> {
        let rest = self.rest();
        let signs = rest.find(|c| !matches!(c, '$' | '@'))?;
        let quotes = rest[signs..].chars().take_while(|c| *c == '"').count();
        let holes = rest[..signs].matches('$').count();
        (quotes > 0).then_some((holes, rest[..signs].contains('@'), quotes))
    }

    fn string(&mut self, (holes, plain, quotes): (usize, bool, usize), depth: usize) {
        // `""` is empty, `"""` begins a raw one.
        let raw = !plain && quotes >= 3;
        let closing = if raw { quotes } else { 1 };
        let mut end = self.at + self.rest().find('"').unwrap_or_default() + closing;
        loop {
            let rest = &self.text[end..];
            let Some(c) = rest.chars().next() else {
                return self.take(TokenKind::Text, end);
            };
            if c == '"' {
                let count = rest.chars().take_while(|c| *c == '"').count();
                if plain && count >= 2 {
                    end += 2;
                } else if count >= closing {
                    // A raw one may end with quotes of its own.
                    end += if raw { count } else { 1 };
                    return self.take(TokenKind::Text, end);
                } else {
                    end += count;
                }
            } else if c == '\n' && !plain && !raw {
                // Not closed.
                return self.take(TokenKind::Text, end);
            } else if c == '\\' && !plain && !raw {
                let next = rest[1..].chars().next().map_or(0, char::len_utf8);
                end += 1 + next;
            } else if c == '{' && holes > 0 {
                let count = rest.chars().take_while(|c| *c == '{').count();
                let opens = if raw { count >= holes } else { count % 2 == 1 };
                end += count;
                if opens && depth < DEPTH {
                    self.take(TokenKind::Text, end);
                    self.code(depth + 1);
                    end = self.at;
                }
            } else {
                end += c.len_utf8();
            }
        }
    }

    /// Code up to the end, or in a string's hole up to the `}` that closes it.
    fn code(&mut self, depth: usize) {
        let mut open = 0usize;
        while let Some(c) = self.rest().chars().next() {
            let rest = self.rest();
            if depth > 0 && open == 0 && matches!(c, '}' | ':' | '"') {
                // What follows `:` is how it is written.
                return;
            }
            let line = self.text[..self.at].rfind('\n').map_or(0, |n| n + 1);
            if c.is_whitespace() {
                self.at += c.len_utf8();
            } else if rest.starts_with("/*") {
                let end = rest
                    .find("*/")
                    .map_or(self.text.len(), |at| self.at + at + 2);
                self.out.comments.push(Span::new(self.at, end));
                self.at = end;
            } else if rest.starts_with("//") {
                let end = self.line();
                self.out.comments.push(Span::new(self.at, end));
                self.at = end;
            } else if c == '#' && self.text[line..self.at].trim().is_empty() {
                self.directive();
            } else if let Some(start) = self.string_start() {
                self.string(start, depth);
            } else if c == '\'' {
                let mut end = self.at + 1;
                let mut escaped = false;
                for c in rest[1..].chars() {
                    if c == '\n' {
                        break;
                    }
                    end += c.len_utf8();
                    if c == '\'' && !escaped {
                        break;
                    }
                    escaped = c == '\\' && !escaped;
                }
                self.take(TokenKind::Text, end);
            } else if c.is_ascii_digit() {
                let mut end = rest.find(|c| !named(c)).unwrap_or(rest.len());
                // `1.5`, not `1.ToString()` or `1..2`.
                let part = rest[end..].strip_prefix('.');
                if let Some(part) = part.filter(|p| p.starts_with(|c: char| c.is_ascii_digit())) {
                    end += 1 + part.find(|c| !named(c)).unwrap_or(part.len());
                }
                self.take(TokenKind::Number, self.at + end);
            } else if named(c) || c == '@' && rest[1..].starts_with(named) {
                let end = rest[1..]
                    .find(|c| !named(c))
                    .map_or(rest.len(), |at| at + 1);
                // In a character of several bytes.
                let end = end.max(c.len_utf8());
                self.take(TokenKind::Word, self.at + end);
            } else if c == '!' && self.asserts() {
                // `shop!.Name`: said to be there.
                self.at += 1;
            } else {
                let sign = SIGNS.iter().find(|sign| rest.starts_with(**sign));
                // `a ?.5 : 1`.
                let sign = sign.filter(|sign| {
                    **sign != "?." || !rest[2..].starts_with(|c: char| c.is_ascii_digit())
                });
                match c {
                    '(' | '[' | '{' => open += 1,
                    ')' | ']' | '}' => open = open.saturating_sub(1),
                    _ => {}
                }
                let length = sign.map_or(c.len_utf8(), |sign| sign.len());
                self.take(TokenKind::Sign, self.at + length);
            }
        }
    }

    /// Whether the `!` here follows what it is said of.
    fn asserts(&self) -> bool {
        let touches = |last: &Token| {
            last.span.end == self.at
                && (last.kind == TokenKind::Word || matches!(last.span.of(self.text), ")" | "]"))
        };
        !self.rest().starts_with("!=") && self.out.tokens.last().is_some_and(touches)
    }
}

pub fn lex(text: &str) -> Lexed {
    let mut lexer = Lexer {
        text,
        at: 0,
        out: Lexed::default(),
    };
    if text.starts_with('\u{feff}') {
        lexer.at = 3;
    }
    lexer.code(0);
    lexer.out
}
