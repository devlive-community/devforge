//! The tokens of a Ruby file. Where a string has code in it, that code's tokens stand between
//! those of the string's parts.

use devforge_classes::{Lexed, Span, Token, TokenKind};

/// Signs of more than a character, the longest first.
const SIGNS: &[&str] = &[
    "<=>", "===", "...", "**=", "<<=", ">>=", "&&=", "||=", "&.", "::", "->", "=>", "==", "!=",
    "<=", ">=", "=~", "!~", "&&", "||", "..", "**", "<<", ">>", "+=", "-=", "*=", "/=", "%=", "|=",
    "&=", "^=",
];
/// The signs that are names of methods, the longest first.
const OPERATORS: &[&str] = &[
    "[]=", "<=>", "===", "[]", "**", "==", "=~", "!=", "!~", "<<", ">>", "<=", ">=", "+@", "-@",
    "+", "-", "*", "/", "%", "<", ">", "!", "&", "|", "^", "~", "`",
];
/// The words an expression follows, rather than an operator.
const BEFORE_VALUE: &[&str] = &[
    "and", "begin", "case", "do", "else", "elsif", "ensure", "if", "in", "not", "or", "puts",
    "raise", "rescue", "return", "then", "unless", "until", "when", "while", "yield",
];

fn named(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || !c.is_ascii()
}

fn closing(open: char) -> char {
    match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        c => c,
    }
}

struct Lexer<'t> {
    text: &'t str,
    at: usize,
    out: Lexed,
    /// The names that end the texts beginning on the next line, and whether they have code.
    heredocs: Vec<(String, bool)>,
}

impl Lexer<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn next(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn take(&mut self, kind: TokenKind, end: usize) {
        if end > self.at {
            let span = Span::new(self.at, end);
            self.out.tokens.push(Token { kind, span });
        }
        self.at = end;
    }

    fn comment(&mut self, end: usize) {
        self.out.comments.push(Span::new(self.at, end));
        self.at = end;
    }

    /// Whether an operator can follow what was written last; else a value begins here.
    fn after_value(&self) -> bool {
        let Some(last) = self.out.tokens.last() else {
            return false;
        };
        let word = last.span.of(self.text);
        // An expression that goes on in the next line ends with its operator.
        if self.text[last.span.end..self.at].contains('\n') {
            return false;
        }
        match last.kind {
            TokenKind::Sign => matches!(word, ")" | "]" | "}"),
            TokenKind::Word => {
                let spaced = self.text[..self.at].ends_with([' ', '\t']);
                let after = self.rest().chars().nth(1);
                let tight = after.is_some_and(|c| !c.is_whitespace() && c != '=');
                // `puts /x/` against `a / b` and `a/b`.
                !BEFORE_VALUE.contains(&word) && !(spaced && tight)
            }
            _ => true,
        }
    }

    /// The parts of a string that ends with `close`, from here on, `opened` bytes in.
    fn string(&mut self, opened: usize, open: char, close: char, code: bool) {
        let mut depth = 0;
        let mut end = self.at + opened;
        while let Some(c) = self.text[end..].chars().next() {
            if c == '\\' {
                end += 1;
                end += self.text[end..].chars().next().map_or(0, char::len_utf8);
            } else if code && self.text[end..].starts_with("#{") {
                end = self.hole(end);
            } else {
                end += c.len_utf8();
                if c == close && depth == 0 {
                    break;
                } else if c == close {
                    depth -= 1;
                } else if c == open {
                    depth += 1;
                }
            }
        }
        self.take(TokenKind::Text, end);
    }

    /// The code in a string that starts with `#{` at `start`; gives where its `}` is.
    fn hole(&mut self, start: usize) -> usize {
        self.take(TokenKind::Text, start + 2);
        self.code(true);
        // The `}` belongs to the string again.
        (self.at + 1).min(self.text.len())
    }

    /// The texts whose names were written on the line before.
    fn texts(&mut self) {
        for (name, code) in std::mem::take(&mut self.heredocs) {
            let mut end = self.at;
            loop {
                let line = self.text[end..].split_inclusive('\n').next();
                let Some(line) = line else {
                    self.take(TokenKind::Text, end);
                    return;
                };
                if line.trim() == name {
                    end += line.trim_end().len();
                    break;
                }
                let stop = end + line.len();
                while code && let Some(hole) = self.text[end..stop.max(end)].find("#{") {
                    end = self.hole(end + hole);
                    if end >= stop {
                        break;
                    }
                }
                end = stop.max(end);
            }
            self.take(TokenKind::Text, end);
            self.at = self.text[end..]
                .find('\n')
                .map_or(self.text.len(), |at| end + at + 1);
        }
    }

    /// `<<~NAME`: its length, the name and whether there is code in the text.
    fn heredoc(&self) -> Option<(usize, String, bool)> {
        let rest = self.rest().strip_prefix("<<")?;
        let inner = rest.trim_start_matches(['~', '-']);
        let marked = inner.len() < rest.len();
        let quote = inner
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\'' | '`'));
        let name = inner.trim_start_matches(['"', '\'', '`']);
        let length = name.find(|c| !named(c)).unwrap_or(name.len());
        let name = &name[..length];
        let sure = marked || quote.is_some() || !self.after_value();
        let upper = name.starts_with(char::is_uppercase);
        let whole = 2 + (rest.len() - inner.len()) + length + quote.map_or(0, |_| 2);
        (sure && !name.is_empty() && (upper || quote.is_some() || marked))
            .then(|| (whole, name.to_string(), quote != Some('\'')))
    }

    /// `%w[a b]`: how long its beginning is, its sign and whether there is code in it.
    fn percent(&self) -> Option<(usize, char, bool)> {
        let mut rest = self.rest().chars().skip(1).peekable();
        let kind = rest.next_if(|c| "wWiIqQrsx".contains(*c));
        let open = rest.next().filter(|c| c.is_ascii_punctuation())?;
        let sure = kind.is_some() || !self.after_value();
        let code = !matches!(kind, Some('w' | 'i' | 'q' | 's'));
        (sure && !(kind.is_none() && open == '='))
            .then(|| (2 + usize::from(kind.is_some()), open, code))
    }

    /// Whether what is at `at` begins a line.
    fn begins_line(&self) -> bool {
        self.at == 0 || self.text[..self.at].ends_with('\n')
    }

    /// Reads code to the end, or past the `}` of a hole in a string.
    fn code(&mut self, hole: bool) {
        let mut depth = 0;
        while let Some(c) = self.next() {
            let rest = self.rest();
            let second = rest[c.len_utf8()..].chars().next().unwrap_or('\n');
            if c == '\n' {
                self.at += 1;
                self.texts();
            } else if c.is_whitespace() {
                self.at += c.len_utf8();
            } else if self.begins_line() && rest.starts_with("=begin") {
                let end = rest.find("\n=end").map_or(rest.len(), |at| {
                    let line = &rest[at + 1..];
                    at + 1 + line.find('\n').unwrap_or(line.len())
                });
                self.comment(self.at + end);
            } else if self.begins_line() && rest.lines().next() == Some("__END__") {
                let end = self.text.len();
                self.out.foreign.push(Span::new(self.at + 7, end));
                self.comment(end);
            } else if let Some(length) = self.operator() {
                self.take(TokenKind::Word, self.at + length);
            } else if c == '#' {
                let line = rest.lines().next().unwrap_or(rest);
                self.comment(self.at + line.trim_end().len());
            } else if matches!(c, '"' | '`') {
                self.string(1, c, c, true);
            } else if c == '\'' {
                self.string(1, c, c, false);
            } else if c == '/' && !self.after_value() {
                self.string(1, c, c, true);
                let flags = self.rest().find(|c: char| !c.is_ascii_lowercase());
                self.at += flags.unwrap_or(0);
            } else if c == '%'
                && let Some((length, open, code)) = self.percent()
            {
                self.string(length, open, closing(open), code);
            } else if c == '<'
                && let Some((length, name, code)) = self.heredoc()
            {
                self.heredocs.push((name, code));
                self.take(TokenKind::Text, self.at + length);
            } else if c == ':' && matches!(second, '"' | '\'') && !self.after_word() {
                self.string(2, second, second, second == '"');
            } else if c == ':' && (named(second)) && !self.after_word() {
                let inner = &rest[1..];
                let end = inner.find(|c| !named(c)).unwrap_or(inner.len());
                let sign = inner[end..].starts_with(['?', '!', '=']);
                let sign = sign && !inner[end + 1..].starts_with(['=', '~', '>']);
                self.take(TokenKind::Text, self.at + 1 + end + usize::from(sign));
            } else if c == ':'
                && !self.after_word()
                && let Some(sign) = OPERATORS.iter().find(|sign| rest[1..].starts_with(**sign))
            {
                self.take(TokenKind::Text, self.at + 1 + sign.len());
            } else if c == '?' && !self.after_value() && !second.is_whitespace() {
                let after = rest.chars().nth(2);
                let end = if after.is_some_and(named) {
                    1
                } else {
                    1 + second.len_utf8()
                };
                let kind = if end == 1 {
                    TokenKind::Sign
                } else {
                    TokenKind::Text
                };
                self.take(kind, self.at + end);
            } else if c == '@' || c == '$' && !second.is_whitespace() {
                let name = if c == '$' {
                    &rest[1..]
                } else {
                    rest.trim_start_matches('@')
                };
                let sign = rest.len() - name.len();
                let end = name.find(|c| !named(c)).unwrap_or(name.len());
                let end = if end == 0 {
                    name.chars().next().map_or(0, char::len_utf8)
                } else {
                    end
                };
                self.take(TokenKind::Variable, self.at + sign + end);
            } else if c.is_ascii_digit() {
                let part = |(at, c): &(usize, char)| {
                    let digit = rest[at + 1..].starts_with(|c: char| c.is_ascii_digit());
                    !(c.is_ascii_alphanumeric() || *c == '_' || *c == '.' && digit)
                };
                let end = rest
                    .char_indices()
                    .find(part)
                    .map_or(rest.len(), |(at, _)| at);
                self.take(TokenKind::Number, self.at + end);
            } else if named(c) {
                let end = rest.find(|c| !named(c)).unwrap_or(rest.len());
                let after = &rest[end..];
                // `empty?`, not `a ?b` or `a != b`.
                let sign = after.starts_with(['?', '!'])
                    && (!after[1..].starts_with('=') || after[1..].starts_with("=="));
                self.take(TokenKind::Word, self.at + end + usize::from(sign));
            } else {
                let sign = SIGNS.iter().find(|sign| rest.starts_with(**sign));
                let length = sign.map_or(c.len_utf8(), |sign| sign.len());
                if hole && c == '{' {
                    depth += 1;
                } else if hole && c == '}' {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                }
                self.take(TokenKind::Sign, self.at + length);
            }
        }
    }

    /// The length of the sign that is defined here: `def <=>(other)`.
    fn operator(&self) -> Option<usize> {
        let last = self.out.tokens.last()?;
        let sign = OPERATORS
            .iter()
            .find(|sign| self.rest().starts_with(**sign))?;
        (last.span.of(self.text) == "def").then_some(sign.len())
    }

    /// Whether a name ends right here, so that `:` is that of `key:` or `a ? b:c`.
    fn after_word(&self) -> bool {
        let last = self.text[..self.at].chars().next_back();
        last.is_some_and(|c| named(c) || matches!(c, '"' | '\'' | ')' | ']' | ':'))
    }
}

pub fn lex(text: &str) -> Lexed {
    let mut lexer = Lexer {
        text,
        at: 0,
        out: Lexed::default(),
        heredocs: Vec::new(),
    };
    while lexer.at < text.len() {
        lexer.code(false);
    }
    lexer.out
}
