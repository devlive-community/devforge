//! The tokens of a PHP file, whose code is between `<?php` and `?>` in a page.

use devforge_classes::{Lexed, Span, Token, TokenKind};

/// Signs of more than a character, the longest first.
const SIGNS: &[&str] = &[
    "<=>", "**=", "...", "<<=", ">>=", "===", "!==", "?->", "??=", "->", "=>", "::", "==", "!=",
    "<=", ">=", "&&", "||", "??", "++", "--", "+=", "-=", "*=", "/=", ".=", "%=", "**", "#[", "|>",
];

fn named(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || !c.is_ascii()
}

struct Lexer<'t> {
    text: &'t str,
    at: usize,
    out: Lexed,
}

impl Lexer<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn end_of(&self, found: Option<usize>, length: usize) -> usize {
        found.map_or(self.text.len(), |at| self.at + at + length)
    }

    fn take(&mut self, kind: TokenKind, end: usize) {
        let span = Span::new(self.at, end);
        self.out.tokens.push(Token { kind, span });
        self.at = end;
    }

    /// The page up to the next code.
    fn page(&mut self) {
        let opened = |text: &str| {
            text.match_indices("<?").find_map(|(at, _)| {
                let after = &text[at + 2..];
                let php = after
                    .get(..3)
                    .is_some_and(|w| w.eq_ignore_ascii_case("php"));
                let length = match after {
                    _ if php => 5,
                    _ if after.starts_with('=') => 3,
                    _ => return None,
                };
                Some((at, length))
            })
        };
        let (page, tag) = opened(self.rest()).unwrap_or((self.rest().len(), 0));
        self.out.foreign.push(Span::new(self.at, self.at + page));
        self.tags(self.at + page);
        self.at += page;
        if tag > 0 {
            let span = Span::new(self.at, self.at + tag);
            self.out.extra.push((span, "keyword"));
            self.at += tag;
        }
    }

    /// Colors the tags of the page from here to `end`.
    fn tags(&mut self, end: usize) {
        let page = &self.text[self.at..end];
        let mut at = 0;
        while let Some(open) = page[at..].find('<') {
            let start = at + open;
            let inner = &page[start..];
            if inner.starts_with("<!--") {
                let close = inner.find("-->").map_or(inner.len(), |c| c + 3);
                let span = Span::new(self.at + start, self.at + start + close);
                self.out.extra.push((span, "comment"));
                at = start + close;
                continue;
            }
            let name = inner[1..].trim_start_matches('/');
            let from = inner.len() - name.len();
            let length = name.find(|c: char| !(c.is_alphanumeric() || c == '-'));
            let length = length.unwrap_or(name.len());
            if length > 0 {
                let from = self.at + start + from;
                self.out
                    .extra
                    .push((Span::new(from, from + length), "keyword"));
            }
            at = start + 1 + length;
        }
    }

    /// Where a string that ends with `quote` ends.
    fn string(&self, quote: char) -> usize {
        let mut escaped = false;
        for (at, c) in self.rest().char_indices().skip(1) {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == quote {
                return self.at + at + 1;
            }
        }
        self.text.len()
    }

    /// Where the text that begins with `<<<NAME` ends.
    fn heredoc(&self) -> Option<usize> {
        let rest = self.rest().strip_prefix("<<<")?;
        let line = rest.find('\n')?;
        let name = rest[..line].trim().trim_matches(['"', '\'']);
        if name.is_empty() || !name.chars().all(named) {
            return None;
        }
        let mut at = self.at + 3 + line + 1;
        for line in self.text[at..].split_inclusive('\n') {
            let inner = line.trim_start();
            let closes = inner.strip_prefix(name);
            if closes.is_some_and(|after| !after.starts_with(named)) {
                return Some(at + (line.len() - inner.len()) + name.len());
            }
            at += line.len();
        }
        Some(self.text.len())
    }

    fn code(&mut self) {
        while let Some(c) = self.rest().chars().next() {
            let rest = self.rest();
            if rest.starts_with("?>") {
                let span = Span::new(self.at, self.at + 2);
                self.out.extra.push((span, "keyword"));
                // It ends a statement too.
                self.take(TokenKind::Sign, span.end);
                return;
            }
            if c.is_whitespace() {
                self.at += c.len_utf8();
            } else if rest.starts_with("/*") {
                let end = self.end_of(rest.find("*/"), 2);
                self.out.comments.push(Span::new(self.at, end));
                self.at = end;
            } else if rest.starts_with("//") || c == '#' && !rest.starts_with("#[") {
                let line = rest.find('\n').unwrap_or(rest.len());
                let line = rest[..line].find("?>").unwrap_or(line);
                let end = self.at + rest[..line].trim_end().len();
                self.out.comments.push(Span::new(self.at, end));
                self.at = end;
            } else if matches!(c, '"' | '\'' | '`') {
                self.take(TokenKind::Text, self.string(c));
            } else if let Some(end) = self.heredoc() {
                self.take(TokenKind::Text, end);
            } else if c == '$' && rest[1..].starts_with(named) {
                let end = rest[1..].find(|c| !named(c));
                let end = end.map_or(self.text.len(), |at| self.at + 1 + at);
                self.take(TokenKind::Variable, end);
            } else if c.is_ascii_digit() {
                let end =
                    rest.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.')));
                self.take(TokenKind::Number, self.end_of(end, 0));
            } else if named(c) || c == '\\' && rest[1..].starts_with(named) {
                // A name with its namespace is one.
                let end = rest.find(|c| !named(c) && c != '\\');
                self.take(TokenKind::Word, self.end_of(end, 0));
            } else {
                let sign = SIGNS.iter().find(|sign| rest.starts_with(**sign));
                let length = sign.map_or(c.len_utf8(), |sign| sign.len());
                self.take(TokenKind::Sign, self.at + length);
            }
        }
    }
}

pub fn lex(text: &str) -> Lexed {
    let mut lexer = Lexer {
        text,
        at: 0,
        out: Lexed::default(),
    };
    while lexer.at < text.len() {
        lexer.page();
        lexer.code();
    }
    lexer.out
}
