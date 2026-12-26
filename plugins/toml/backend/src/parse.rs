//! TOML as it is written: tables, entries and values with their places, also of a file that is
//! being typed.

use devforge_json_schema::Span;

/// How deep values may lie in each other.
const DEEPEST: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    String(String),
    Number(f64),
    Bool(bool),
    /// A date, a time or both.
    Date,
    Array(Vec<Value>),
    Table(Vec<Entry>),
    /// Nothing, or nothing TOML knows.
    Invalid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Value {
    pub span: Span,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub keys: Vec<Key>,
    /// Where its `=` stands, once it is typed.
    pub equals: Option<usize>,
    pub value: Value,
    pub span: Span,
}

/// `[keys]` or `[[keys]]` with the entries below it.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub keys: Vec<Key>,
    /// One more of an array of tables.
    pub array: bool,
    pub header: Span,
    pub entries: Vec<Entry>,
    /// Where its last entry ends, or its header.
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub span: Span,
    pub key: &'static str,
    /// The name the problem is about, if it is about one.
    pub name: Option<String>,
    pub warning: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Document {
    /// The entries before the first table.
    pub entries: Vec<Entry>,
    pub tables: Vec<Table>,
    pub comments: Vec<Span>,
    pub problems: Vec<Problem>,
}

pub fn parse(text: &str) -> Document {
    let mut parser = Parser {
        text,
        at: 0,
        document: Document::default(),
    };
    parser.document();
    parser.document
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    document: Document,
}

fn is_bare(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-')
}

/// Whether `name` can be written without quotes.
pub fn is_bare_key(name: &str) -> bool {
    !name.is_empty() && name.chars().all(is_bare)
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn eat(&mut self, what: &str) -> bool {
        let there = self.rest().starts_with(what);
        if there {
            self.at += what.len();
        }
        there
    }

    fn eat_while(&mut self, of: impl Fn(char) -> bool) -> Span {
        let start = self.at;
        let rest = self.rest();
        self.at += rest.find(|c| !of(c)).unwrap_or(rest.len());
        Span::new(start, self.at)
    }

    fn problem(&mut self, span: Span, key: &'static str) {
        self.document.problems.push(Problem {
            span,
            key,
            name: None,
            warning: false,
        });
    }

    fn space(&mut self) {
        self.eat_while(|c| matches!(c, ' ' | '\t'));
    }

    fn comment(&mut self) {
        if self.peek() == Some('#') {
            let mut span = self.eat_while(|c| c != '\n');
            if self.text[span.start..span.end].ends_with('\r') {
                span.end -= 1;
            }
            self.document.comments.push(span);
        }
    }

    /// Past white space, line ends and comments.
    fn blank(&mut self) {
        loop {
            self.eat_while(char::is_whitespace);
            if self.peek() != Some('#') {
                return;
            }
            self.comment();
        }
    }

    fn document(&mut self) {
        self.eat("\u{feff}");
        loop {
            self.blank();
            if self.peek().is_none() {
                return;
            }
            if self.peek() == Some('[') {
                self.table();
            } else {
                let entry = self.entry(0);
                let end = entry.span.end;
                match self.document.tables.last_mut() {
                    Some(table) => {
                        table.entries.push(entry);
                        table.end = end;
                    }
                    None => self.document.entries.push(entry),
                }
            }
            self.space();
            self.comment();
            if !matches!(self.peek(), None | Some('\n' | '\r')) {
                let rest = self.eat_while(|c| !matches!(c, '\n' | '\r' | '#'));
                // What could not be read as a value was told of already.
                let told = |p: &Problem| p.span.end >= rest.start.saturating_sub(1);
                if !self.document.problems.last().is_some_and(told) {
                    self.problem(rest, "toml.end-expected");
                }
                self.comment();
            }
        }
    }

    fn table(&mut self) {
        let start = self.at;
        let array = self.eat("[[");
        if !array {
            self.eat("[");
        }
        let keys = self.keys();
        self.space();
        let close = if array { "]]" } else { "]" };
        if !self.eat(close) {
            self.eat("]");
            self.problem(Span::new(start, self.at), "toml.unclosed-header");
        }
        self.document.tables.push(Table {
            keys,
            array,
            header: Span::new(start, self.at),
            entries: Vec::new(),
            end: self.at,
        });
    }

    fn keys(&mut self) -> Vec<Key> {
        let mut keys = Vec::new();
        loop {
            self.space();
            let start = self.at;
            let name = match self.peek() {
                Some(quote @ ('"' | '\'')) => self.line_string(quote),
                Some(c) if is_bare(c) => {
                    let span = self.eat_while(is_bare);
                    self.text[span.start..span.end].to_string()
                }
                _ => {
                    // Something else that was meant as a name.
                    let wrong = self.eat_while(|c| {
                        !c.is_whitespace() && !matches!(c, '=' | '.' | ']' | '#' | ',' | '}')
                    });
                    self.problem(wrong, "toml.key-expected");
                    if wrong.start == wrong.end {
                        return keys;
                    }
                    self.text[wrong.start..wrong.end].to_string()
                }
            };
            keys.push(Key {
                name,
                span: Span::new(start, self.at),
            });
            let end = self.at;
            self.space();
            if !self.eat(".") {
                self.at = end;
                return keys;
            }
        }
    }

    fn entry(&mut self, depth: usize) -> Entry {
        let start = self.at;
        let before = self.at;
        let keys = self.keys();
        let end = self.at;
        self.space();
        let equals = self.at;
        let missing = Value {
            span: Span::new(end, end),
            kind: Kind::Invalid,
        };
        if !self.eat("=") {
            self.at = end;
            if !keys.is_empty() {
                self.problem(Span::new(start, end), "toml.equals-expected");
            } else if self.at == before {
                // Nothing was read: one character goes, so that the reading does.
                self.at += self.peek().map_or(0, char::len_utf8);
            }
            return Entry {
                keys,
                equals: None,
                value: missing,
                span: Span::new(start, self.at),
            };
        }
        let after = self.at;
        self.space();
        if matches!(self.peek(), None | Some('\n' | '\r' | '#' | ',' | '}')) {
            self.problem(Span::new(equals, after), "toml.value-expected");
            return Entry {
                keys,
                equals: Some(equals),
                value: Value {
                    span: Span::new(self.at, self.at),
                    kind: Kind::Invalid,
                },
                span: Span::new(start, self.at),
            };
        }
        let value = self.value(depth);
        Entry {
            keys,
            equals: Some(equals),
            span: Span::new(start, self.at),
            value,
        }
    }

    fn value(&mut self, depth: usize) -> Value {
        let start = self.at;
        let kind = match self.peek() {
            Some(quote @ ('"' | '\'')) => {
                let three = if quote == '"' { "\"\"\"" } else { "'''" };
                Kind::String(if self.rest().starts_with(three) {
                    self.long_string(quote, three)
                } else {
                    self.line_string(quote)
                })
            }
            Some('[' | '{') if depth >= DEEPEST => {
                self.at = self.text.len();
                self.problem(Span::new(start, start + 1), "toml.too-deep");
                Kind::Invalid
            }
            Some('[') => self.array(depth + 1),
            Some('{') => self.inline(depth + 1),
            _ => self.plain(),
        };
        Value {
            span: Span::new(start, self.at),
            kind,
        }
    }

    fn array(&mut self, depth: usize) -> Kind {
        let start = self.at;
        self.eat("[");
        let mut items: Vec<Value> = Vec::new();
        loop {
            self.blank();
            match self.peek() {
                None => {
                    self.problem(Span::new(start, start + 1), "toml.unclosed-array");
                    return Kind::Array(items);
                }
                Some(']') => {
                    self.at += 1;
                    return Kind::Array(items);
                }
                Some(',') => {
                    self.problem(Span::new(self.at, self.at + 1), "toml.value-expected");
                    self.at += 1;
                    continue;
                }
                _ => {}
            }
            let before = self.at;
            items.push(self.value(depth));
            let end = self.at;
            if end == before {
                self.at += self.peek().map_or(0, char::len_utf8);
                continue;
            }
            self.blank();
            if !self.eat(",") && !matches!(self.peek(), None | Some(']')) {
                // The next line is an entry of its own: this array was never closed.
                if self.starts_entry() {
                    self.at = end;
                    self.problem(Span::new(start, start + 1), "toml.unclosed-array");
                    return Kind::Array(items);
                }
                self.problem(Span::new(end, end), "toml.comma-expected");
            }
        }
    }

    /// Whether a line starts here that reads `name =`.
    fn starts_entry(&self) -> bool {
        let line_start = self.text[..self.at].trim_end_matches([' ', '\t']);
        let line = self.rest().lines().next().unwrap_or_default();
        let name = line.trim_start_matches(|c| is_bare(c) || matches!(c, '.' | '"'));
        line_start.ends_with('\n') && name.len() < line.len() && name.trim_start().starts_with('=')
    }

    fn inline(&mut self, depth: usize) -> Kind {
        let start = self.at;
        self.eat("{");
        let mut entries = Vec::new();
        loop {
            self.blank();
            match self.peek() {
                Some('}') => {
                    self.at += 1;
                    return Kind::Table(entries);
                }
                None => {
                    self.problem(Span::new(start, start + 1), "toml.unclosed-table");
                    return Kind::Table(entries);
                }
                _ => {}
            }
            if self.starts_entry() && self.text[start..self.at].contains('\n') && entries.is_empty()
            {
                // `{` typed above other entries.
                self.problem(Span::new(start, start + 1), "toml.unclosed-table");
                self.at = start + 1;
                return Kind::Table(entries);
            }
            entries.push(self.entry(depth));
            let end = self.at;
            self.blank();
            if !self.eat(",") && !matches!(self.peek(), None | Some('}')) {
                if self.starts_entry() {
                    self.at = end;
                    self.problem(Span::new(start, start + 1), "toml.unclosed-table");
                    return Kind::Table(entries);
                }
                self.problem(Span::new(end, end), "toml.comma-expected");
            }
        }
    }

    /// A string in `quote`s on one line, or a key.
    fn line_string(&mut self, quote: char) -> String {
        let start = self.at;
        self.at += 1;
        let mut out = String::new();
        loop {
            match self.peek() {
                None | Some('\n' | '\r') => {
                    self.problem(Span::new(start, self.at), "toml.unterminated-string");
                    return out;
                }
                Some(c) if c == quote => {
                    self.at += 1;
                    return out;
                }
                Some('\\') if quote == '"' => self.escape(&mut out),
                Some(c) => {
                    self.at += c.len_utf8();
                    out.push(c);
                }
            }
        }
    }

    fn long_string(&mut self, quote: char, three: &str) -> String {
        let start = self.at;
        self.at += 3;
        if !self.eat("\r\n") {
            self.eat("\n");
        }
        let mut out = String::new();
        loop {
            if self.eat(three) {
                // Up to two quotes may stand before the closing ones.
                for _ in 0..2 {
                    if self.peek() == Some(quote) {
                        self.at += 1;
                        out.push(quote);
                    }
                }
                return out;
            }
            match self.peek() {
                None => {
                    self.problem(Span::new(start, start + 3), "toml.unterminated-string");
                    return out;
                }
                Some('\\') if quote == '"' => {
                    let line = self.rest()[1..].trim_start_matches([' ', '\t']);
                    if line.starts_with(['\n', '\r']) {
                        // The end of the line and what the next begins with do not count.
                        self.at += 1;
                        self.eat_while(char::is_whitespace);
                    } else {
                        self.escape(&mut out);
                    }
                }
                Some(c) => {
                    self.at += c.len_utf8();
                    out.push(c);
                }
            }
        }
    }

    fn escape(&mut self, out: &mut String) {
        let start = self.at;
        self.at += 1;
        let c = self.peek();
        let digits = match c {
            Some('u') => 4,
            Some('U') => 8,
            Some('x') => 2,
            _ => 0,
        };
        let plain = match c {
            Some('b') => Some('\u{8}'),
            Some('t') => Some('\t'),
            Some('n') => Some('\n'),
            Some('f') => Some('\u{c}'),
            Some('r') => Some('\r'),
            Some('e') => Some('\u{1b}'),
            Some(c @ ('"' | '\\')) => Some(c),
            _ => None,
        };
        if let Some(c) = plain {
            self.at += 1;
            out.push(c);
            return;
        }
        if digits > 0 {
            let code = self.rest().get(1..=digits);
            let code = code.and_then(|code| u32::from_str_radix(code, 16).ok());
            if let Some(c) = code.and_then(char::from_u32) {
                self.at += 1 + digits;
                out.push(c);
                return;
            }
        }
        if let Some(c) = c.filter(|c| !matches!(c, '\n' | '\r')) {
            self.at += c.len_utf8();
        }
        self.problem(Span::new(start, self.at), "toml.bad-escape");
    }

    /// A number, a date, `true` or `false`.
    fn plain(&mut self) -> Kind {
        let ends = |c: char| c.is_whitespace() || matches!(c, ',' | ']' | '}' | '#' | '[' | '{');
        let mut span = self.eat_while(|c| !ends(c));
        // A date and a time may have a space between them.
        let time = self.rest().strip_prefix(' ').unwrap_or_default().as_bytes();
        if is_date(&self.text[span.start..span.end])
            && matches!(time, [a, b, b':', ..] if a.is_ascii_digit() && b.is_ascii_digit())
        {
            self.at += 1;
            span.end = self.eat_while(|c| !ends(c)).end;
        }
        let word = &self.text[span.start..span.end];
        let kind = match word {
            "true" => Some(Kind::Bool(true)),
            "false" => Some(Kind::Bool(false)),
            _ => number(word)
                .map(Kind::Number)
                .or_else(|| (is_date(word) || is_time(word)).then_some(Kind::Date)),
        };
        kind.unwrap_or_else(|| {
            let key = if word.starts_with(|c: char| c.is_alphabetic()) {
                "toml.unquoted-string"
            } else {
                "toml.unknown-value"
            };
            // Text with spaces is one mistake, not one for each word.
            if key == "toml.unquoted-string" {
                span.end = self
                    .eat_while(|c| !matches!(c, '\n' | '\r' | ',' | ']' | '}' | '#'))
                    .end;
            }
            self.problem(span, key);
            Kind::Invalid
        })
    }
}

fn number(word: &str) -> Option<f64> {
    let bare = word.strip_prefix(['+', '-']).unwrap_or(word);
    let sign = if word.starts_with('-') { -1.0 } else { 1.0 };
    match bare {
        "inf" => return Some(sign * f64::INFINITY),
        "nan" => return Some(f64::NAN),
        _ => {}
    }
    // `_` only between digits.
    let bytes = bare.as_bytes();
    let lone = |at: usize| {
        let digit = |at: Option<usize>| {
            at.and_then(|at| bytes.get(at))
                .is_some_and(u8::is_ascii_hexdigit)
        };
        bytes[at] == b'_' && !(digit(at.checked_sub(1)) && digit(Some(at + 1)))
    };
    if (0..bytes.len()).any(lone) {
        return None;
    }
    let digits = bare.replace('_', "");
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(digits) = digits.strip_prefix(prefix) {
            let value = u64::from_str_radix(digits, radix).ok()?;
            #[allow(clippy::cast_precision_loss)]
            return (bare.len() == word.len()).then_some(value as f64);
        }
    }
    let whole = digits.split(['.', 'e', 'E']).next().unwrap_or_default();
    let known = digits.starts_with(|c: char| c.is_ascii_digit())
        && digits.ends_with(|c: char| c.is_ascii_digit())
        && digits
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
        && !digits.contains(".e")
        && !digits.contains(".E")
        && (whole == "0" || !whole.starts_with('0'));
    known.then(|| digits.parse::<f64>().ok().map(|n| sign * n))?
}

/// Whether `text` reads like `pattern`, where `0` stands for a digit.
fn like(text: &str, pattern: &str) -> bool {
    text.len() == pattern.len()
        && text.bytes().zip(pattern.bytes()).all(|(c, p)| match p {
            b'0' => c.is_ascii_digit(),
            _ => c == p,
        })
}

fn is_time(word: &str) -> bool {
    let (time, fraction) = word.split_once('.').unwrap_or((word, "0"));
    (like(time, "00:00:00") || like(time, "00:00"))
        && !fraction.is_empty()
        && fraction.bytes().all(|c| c.is_ascii_digit())
}

fn is_date(word: &str) -> bool {
    let Some((date, rest)) = word.split_at_checked(10) else {
        return false;
    };
    if !like(date, "0000-00-00") {
        return false;
    }
    let Some(time) = rest.strip_prefix(['T', 't', ' ']) else {
        return rest.is_empty();
    };
    let zone = time.trim_end_matches(['Z', 'z']);
    if zone.len() < time.len() {
        return zone.len() + 1 == time.len() && is_time(zone);
    }
    match time.rfind(['+', '-']) {
        Some(at) => is_time(&time[..at]) && like(&time[at + 1..], "00:00"),
        None => is_time(time),
    }
}

#[cfg(test)]
#[path = "parse_test.rs"]
mod tests;
