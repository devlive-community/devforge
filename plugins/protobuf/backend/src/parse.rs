//! Protocol Buffers files read into what they declare and the types they name.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Serialize for Span {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (self.start, self.end).serialize(serializer)
    }
}

impl Span {
    pub fn of<'t>(&self, text: &'t str) -> &'t str {
        text.get(self.start..self.end).unwrap_or_default()
    }

    pub fn touches(&self, offset: usize) -> bool {
        self.start <= offset && offset <= self.end
    }

    /// From the start of this one to the end of `other`.
    pub fn to(self, other: Self) -> Self {
        Self {
            start: self.start,
            end: other.end.max(self.start),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Word,
    Number,
    Text,
    Sign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Message,
    Enum,
    Service,
    Rpc,
    Field,
    Value,
    Oneof,
    Extend,
}

impl Kind {
    /// Whether fields can have it as their type.
    pub fn is_type(self) -> bool {
        matches!(self, Self::Message | Self::Enum)
    }
}

/// Something a file declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    pub name: Span,
    /// The whole declaration.
    pub span: Span,
    /// What is between its braces.
    pub body: Option<Span>,
    /// Its name with its package and what it is in, without a dot before.
    pub full: String,
    /// The item it is in.
    pub parent: Option<usize>,
    pub number: Option<(i64, Span)>,
    /// What the outline says beside the name: a field's type, what a call takes and gives.
    pub detail: String,
    /// The numbers a message or an enum sets aside, both ends included.
    pub reserved: Vec<(i64, i64)>,
    pub reserved_names: Vec<String>,
    /// Whether two values of an enum may have the same number.
    pub alias: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UseKind {
    /// The type of a field, or what is extended.
    Type,
    /// What a call takes or gives: a message.
    Message,
    /// The name of an extension, as `(google.api.http)` in an option.
    Extension,
}

/// A name that stands for something declared elsewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Use {
    pub kind: UseKind,
    pub span: Span,
    /// What it is in: its name is looked for there first, then outward.
    pub scope: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    pub path: String,
    /// The path without its quotes.
    pub span: Span,
    pub public: bool,
    pub statement: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mistake {
    pub span: Span,
    pub key: &'static str,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct File {
    pub tokens: Vec<Token>,
    pub comments: Vec<Span>,
    /// `proto2`, `proto3` or an edition; `None` when the file does not say.
    pub syntax: Option<String>,
    pub package: String,
    pub imports: Vec<Import>,
    /// After what a new import goes.
    pub head: usize,
    pub items: Vec<Item>,
    pub uses: Vec<Use>,
    pub mistakes: Vec<Mistake>,
}

/// The types that need no declaration.
pub const SCALARS: &[&str] = &[
    "double", "float", "int32", "int64", "uint32", "uint64", "sint32", "sint64", "fixed32",
    "fixed64", "sfixed32", "sfixed64", "bool", "string", "bytes",
];

fn tokenize(text: &str, file: &mut File) {
    let bytes = text.as_bytes();
    let mut at = 0;
    let until = |mut end: usize, more: &dyn Fn(u8) -> bool| {
        while bytes.get(end).is_some_and(|b| more(*b)) {
            end += 1;
        }
        end
    };
    while let Some(&byte) = bytes.get(at) {
        let start = at;
        let kind = match byte {
            b if b.is_ascii_whitespace() => {
                at += 1;
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                at = until(at, &|b| b != b'\n' && b != b'\r');
                file.comments.push(Span { start, end: at });
                continue;
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                let close = text[at + 2..].find("*/");
                at = close.map_or(text.len(), |close| at + close + 4);
                let span = Span { start, end: at };
                file.comments.push(span);
                if close.is_none() {
                    file.mistakes.push(Mistake {
                        span: Span {
                            start,
                            end: start + 2,
                        },
                        key: "protobuf.open",
                        name: "*/".into(),
                    });
                }
                continue;
            }
            b'"' | b'\'' => {
                at += 1;
                while bytes.get(at).is_some_and(|b| *b != byte && *b != b'\n') {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                at = at.min(text.len());
                while !text.is_char_boundary(at) {
                    at += 1;
                }
                if bytes.get(at) == Some(&byte) {
                    at += 1;
                } else {
                    file.mistakes.push(Mistake {
                        span: Span { start, end: at },
                        key: "protobuf.open",
                        name: char::from(byte).to_string(),
                    });
                }
                TokenKind::Text
            }
            b if b.is_ascii_digit() => {
                at = until(at, &|b| b.is_ascii_alphanumeric() || b == b'.');
                TokenKind::Number
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                at = until(at, &|b| b.is_ascii_alphanumeric() || b == b'_');
                TokenKind::Word
            }
            _ => {
                at += text[at..].chars().next().map_or(1, char::len_utf8);
                TokenKind::Sign
            }
        };
        file.tokens.push(Token {
            kind,
            span: Span { start, end: at },
        });
    }
}

/// The value of a whole number as the language writes it.
pub fn number(word: &str) -> Option<i64> {
    if let Some(hex) = word.strip_prefix("0x").or(word.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).ok();
    }
    match word.strip_prefix('0') {
        Some(octal) if !octal.is_empty() => i64::from_str_radix(octal, 8).ok(),
        _ => word.parse().ok(),
    }
}

struct Parser<'t> {
    text: &'t str,
    at: usize,
    file: File,
    /// Where one mistake was found: what follows from it is no other.
    failed: Option<usize>,
}

impl Parser<'_> {
    fn token(&self, ahead: usize) -> Option<Token> {
        self.file.tokens.get(self.at + ahead).copied()
    }

    fn word(&self, ahead: usize) -> &str {
        self.token(ahead).map_or("", |t| t.span.of(self.text))
    }

    fn is_word(&self, ahead: usize) -> bool {
        self.token(ahead).is_some_and(|t| t.kind == TokenKind::Word)
    }

    fn before(&self) -> Option<Span> {
        let read = self.at.min(self.file.tokens.len());
        read.checked_sub(1).map(|at| self.file.tokens[at].span)
    }

    /// The end of the token before.
    fn end(&self) -> usize {
        self.before().map_or(0, |span| span.end)
    }

    fn start(&self) -> usize {
        self.token(0).map_or(self.text.len(), |t| t.span.start)
    }

    fn take(&mut self, sign: &str) -> bool {
        let is = self.word(0) == sign;
        self.at += usize::from(is);
        is
    }

    fn mistake(&mut self, key: &'static str, name: &str, span: Span) {
        self.file.mistakes.push(Mistake {
            span,
            key,
            name: name.to_string(),
        });
    }

    /// Takes `sign`, or says that it is missing after what is before.
    fn expect(&mut self, sign: &str) -> bool {
        if self.take(sign) {
            return true;
        }
        self.missing(sign);
        false
    }

    fn missing(&mut self, what: &str) {
        if self.failed == Some(self.at) {
            return;
        }
        self.failed = Some(self.at);
        let before = self.before();
        // A quote nothing closes took the rest of the line.
        if self.file.mistakes.iter().any(|m| Some(m.span) == before) {
            return;
        }
        let span = before.unwrap_or(Span {
            start: 0,
            end: self.text.len().min(1),
        });
        let key = if what == "name" {
            "protobuf.no-name"
        } else {
            "protobuf.missing"
        };
        self.mistake(key, what, span);
    }

    /// Goes on after the statement that was not understood.
    fn recover(&mut self) {
        self.failed = None;
        let line = self.end();
        while let Some(token) = self.token(0) {
            match token.span.of(self.text) {
                ";" => {
                    self.at += 1;
                    return;
                }
                "{" => {
                    self.block();
                    return;
                }
                "}" => return,
                _ => {}
            }
            // A statement not ended yet does not take the next line with it.
            let between = self.text.get(line..token.span.start).unwrap_or_default();
            if between.contains('\n') && token.kind == TokenKind::Word {
                return;
            }
            self.at += 1;
        }
    }

    /// Goes past a block, `{` or `[` or `(` first.
    fn block(&mut self) {
        let mut depth = 0usize;
        while self.token(0).is_some() {
            match self.word(0) {
                "{" | "[" | "(" => depth += 1,
                "}" | "]" | ")" => depth = depth.saturating_sub(1),
                _ => {}
            }
            self.at += 1;
            if depth == 0 {
                return;
            }
        }
    }

    fn name(&mut self) -> Option<Span> {
        if self.is_word(0) {
            self.at += 1;
            return Some(self.file.tokens[self.at - 1].span);
        }
        self.missing("name");
        None
    }

    /// `a.b.C` or `.a.b.C`.
    fn dotted(&mut self) -> Option<Span> {
        let start = self.token(0)?.span;
        self.take(".");
        let mut end = self.name()?;
        while self.word(0) == "." && self.is_word(1) {
            self.at += 2;
            end = self.file.tokens[self.at - 1].span;
        }
        Some(start.to(end))
    }

    fn named(&self, scope: &str, name: Span) -> String {
        let name = name.of(self.text);
        if scope.is_empty() {
            name.to_string()
        } else {
            format!("{scope}.{name}")
        }
    }

    fn use_of(&mut self, kind: UseKind, span: Span, scope: &str) {
        self.file.uses.push(Use {
            kind,
            span,
            scope: scope.to_string(),
        });
    }

    /// Goes up to the `;` or the bracket that ends an option, noting the extensions it names.
    fn option_rest(&mut self, scope: &str, ends: &[&str]) {
        let mut depth = 0usize;
        while let Some(token) = self.token(0) {
            let word = token.span.of(self.text);
            if depth == 0 && ends.contains(&word) {
                return;
            }
            match word {
                "(" => {
                    self.at += 1;
                    if let Some(span) = self.dotted() {
                        self.use_of(UseKind::Extension, span, scope);
                    }
                    continue;
                }
                "{" | "[" => depth += 1,
                "}" | "]" if depth == 0 => return,
                "}" | "]" => depth -= 1,
                _ => {}
            }
            self.at += 1;
        }
    }

    fn option(&mut self, scope: &str, owner: Option<usize>) {
        self.at += 1;
        let alias = self.word(0) == "allow_alias" && self.word(2) == "true";
        if let Some(owner) = owner.filter(|_| alias) {
            self.file.items[owner].alias = true;
        }
        self.option_rest(scope, &[";"]);
        self.expect(";");
    }

    fn add(
        &mut self,
        kind: Kind,
        from: usize,
        name: Span,
        scope: &str,
        parent: Option<usize>,
    ) -> usize {
        let full = self.named(scope, name);
        self.file.items.push(Item {
            kind,
            name,
            span: Span {
                start: from,
                end: name.end,
            },
            body: None,
            full,
            parent,
            number: None,
            detail: String::new(),
            reserved: Vec::new(),
            reserved_names: Vec::new(),
            alias: false,
        });
        self.file.items.len() - 1
    }

    /// Reads `{ … }` of `owner`, each statement with `each`, which tells whether it understood.
    fn body(&mut self, owner: usize, each: &mut dyn FnMut(&mut Self) -> bool) {
        if self.word(0) != "{" {
            self.missing("{");
            self.file.items[owner].span.end = self.end();
            return;
        }
        let open = self.file.tokens[self.at].span;
        self.at += 1;
        let start = self.end();
        while self.token(0).is_some() && self.word(0) != "}" {
            let before = self.at;
            if self.take(";") {
                continue;
            }
            if !each(self) {
                self.recover();
                self.at = self.at.max(before + 1);
            }
        }
        let end = self.start();
        self.file.items[owner].body = Some(Span { start, end });
        if !self.take("}") {
            self.mistake("protobuf.open", "}", open);
        }
        self.file.items[owner].span.end = self.end();
    }

    fn message(&mut self, from: usize, scope: &str, parent: Option<usize>) -> bool {
        self.at += 1;
        let Some(name) = self.name() else {
            return false;
        };
        let item = self.add(Kind::Message, from, name, scope, parent);
        self.fields(item);
        true
    }

    /// The body of a message, a group, an extension or a choice.
    fn fields(&mut self, item: usize) {
        let kind = self.file.items[item].kind;
        // A choice and an extension give what is in them no name of their own.
        let scope = if kind == Kind::Message {
            self.file.items[item].full.clone()
        } else {
            let full = &self.file.items[item].full;
            full.rsplit_once('.').map_or("", |(scope, _)| scope).into()
        };
        self.body(item, &mut |parser| parser.member(item, &scope));
    }

    fn member(&mut self, owner: usize, scope: &str) -> bool {
        let from = self.start();
        // A field may have a type of these names only when `=` comes after its name.
        let declares = self.is_word(1) && self.word(2) != "=" || !self.is_word(1);
        match self.word(0) {
            "message" if declares => return self.message(from, scope, Some(owner)),
            "enum" if declares => return self.enumeration(from, scope, Some(owner)),
            "extend" if self.word(2) != "=" => return self.extend(from, scope, Some(owner)),
            "oneof" if declares => {
                self.at += 1;
                let Some(name) = self.name() else {
                    return false;
                };
                let item = self.add(Kind::Oneof, from, name, scope, Some(owner));
                self.fields(item);
                return true;
            }
            "option" if self.word(2) != "=" || self.word(1) != "." => {
                self.option(scope, Some(owner));
                return true;
            }
            "reserved" | "extensions" => return self.reserved(owner, scope),
            _ => {}
        }
        self.field(from, owner, scope)
    }

    fn field(&mut self, from: usize, owner: usize, scope: &str) -> bool {
        let labels = ["optional", "required", "repeated"];
        let labeled = labels.contains(&self.word(0)) && (self.is_word(1) || self.word(1) == ".");
        let kind_from = self.start();
        self.at += usize::from(labeled);
        if self.word(0) == "map" && self.word(1) == "<" {
            self.at += 2;
            for close in [",", ">"] {
                let Some(name) = self.dotted() else {
                    return false;
                };
                self.type_name(name, scope);
                if !self.expect(close) {
                    return false;
                }
            }
        } else {
            let group = self.word(0) == "group";
            if !self.is_word(0) && self.word(0) != "." {
                let at = self.token(0).map(|t| t.span);
                let span = at.unwrap_or(Span {
                    start: from,
                    end: self.text.len(),
                });
                self.mistake("protobuf.unexpected", span.of(self.text), span);
                return false;
            }
            let Some(name) = self.dotted() else {
                return false;
            };
            if !group {
                self.type_name(name, scope);
            }
        }
        let detail = self.text[kind_from..self.end()].to_string();
        let Some(name) = self.name() else {
            return false;
        };
        let group = detail.ends_with("group");
        let kind = if group { Kind::Message } else { Kind::Field };
        let item = self.add(kind, from, name, scope, Some(owner));
        self.file.items[item].detail = detail;
        self.numbered(item, scope);
        if group {
            self.fields(item);
            return true;
        }
        let done = self.expect(";");
        self.file.items[item].span.end = self.end();
        done
    }

    fn type_name(&mut self, span: Span, scope: &str) {
        if !SCALARS.contains(&span.of(self.text)) {
            self.use_of(UseKind::Type, span, scope);
        }
    }

    /// `= 5` and the options after it.
    fn numbered(&mut self, item: usize, scope: &str) {
        if !self.expect("=") {
            return;
        }
        let from = self.start();
        let minus = self.take("-");
        match self.token(0).filter(|t| t.kind == TokenKind::Number) {
            Some(token) => {
                self.at += 1;
                let value = number(token.span.of(self.text));
                let span = Span {
                    start: from,
                    end: token.span.end,
                };
                let value = value.map(|n| (if minus { -n } else { n }, span));
                self.file.items[item].number = value;
            }
            None => self.missing("1"),
        }
        self.file.items[item].span.end = self.end();
        if self.take("[") {
            self.option_rest(scope, &["]"]);
            self.expect("]");
        }
    }

    /// `reserved 2, 9 to 11, "foo";` and `extensions 100 to max;`.
    fn reserved(&mut self, owner: usize, scope: &str) -> bool {
        let numbers = self.word(0) == "reserved";
        self.at += 1;
        while let Some(token) = self.token(0) {
            let word = token.span.of(self.text).to_string();
            match (token.kind, word.as_str()) {
                (_, ";" | "}") => break,
                (_, "[") => {
                    self.at += 1;
                    self.option_rest(scope, &["]"]);
                }
                (TokenKind::Text, _) => {
                    let name = word.trim_matches(['"', '\'']).to_string();
                    self.file.items[owner].reserved_names.push(name);
                }
                (TokenKind::Word, "to" | "max") => {}
                (TokenKind::Word, _) => self.file.items[owner].reserved_names.push(word),
                (TokenKind::Number, _) => {
                    let minus =
                        self.at > 0 && self.file.tokens[self.at - 1].span.of(self.text) == "-";
                    let Some(value) = number(&word).filter(|_| numbers) else {
                        self.at += 1;
                        continue;
                    };
                    let value = if minus { -value } else { value };
                    let mut end = value;
                    if self.word(1) == "to" {
                        let last = self.word(2);
                        end = if last == "max" {
                            i64::MAX
                        } else {
                            number(last).unwrap_or(value)
                        };
                        self.at += 2;
                    }
                    self.file.items[owner].reserved.push((value, end));
                }
                _ => {}
            }
            self.at += 1;
        }
        self.expect(";")
    }

    fn enumeration(&mut self, from: usize, scope: &str, parent: Option<usize>) -> bool {
        self.at += 1;
        let Some(name) = self.name() else {
            return false;
        };
        let item = self.add(Kind::Enum, from, name, scope, parent);
        let scope = scope.to_string();
        self.body(item, &mut |parser| {
            let from = parser.start();
            match parser.word(0) {
                "option" if parser.word(1) != "=" => {
                    parser.option(&scope, Some(item));
                    return true;
                }
                "reserved" if parser.word(1) != "=" => return parser.reserved(item, &scope),
                _ => {}
            }
            let Some(name) = parser.name() else {
                return false;
            };
            // The names of values belong to what the enum is in.
            let value = parser.add(Kind::Value, from, name, &scope, Some(item));
            parser.numbered(value, &scope);
            let done = parser.expect(";");
            parser.file.items[value].span.end = parser.end();
            done
        });
        true
    }

    fn extend(&mut self, from: usize, scope: &str, parent: Option<usize>) -> bool {
        self.at += 1;
        let Some(name) = self.dotted() else {
            return false;
        };
        self.type_name(name, scope);
        let item = self.add(Kind::Extend, from, name, "", parent);
        self.file.items[item].full = self.named(scope, name);
        let scope = scope.to_string();
        self.body(item, &mut |parser| parser.member(item, &scope));
        true
    }

    fn service(&mut self, from: usize, package: &str) -> bool {
        self.at += 1;
        let Some(name) = self.name() else {
            return false;
        };
        let item = self.add(Kind::Service, from, name, package, None);
        let scope = self.file.items[item].full.clone();
        self.body(item, &mut |parser| match parser.word(0) {
            "option" => {
                parser.option(&scope, None);
                true
            }
            "rpc" => parser.rpc(item, &scope),
            other => {
                let other = other.to_string();
                let span = parser.file.tokens[parser.at].span;
                parser.mistake("protobuf.unexpected", &other, span);
                false
            }
        });
        true
    }

    fn rpc(&mut self, service: usize, scope: &str) -> bool {
        let from = self.start();
        self.at += 1;
        let Some(name) = self.name() else {
            return false;
        };
        let item = self.add(Kind::Rpc, from, name, scope, Some(service));
        let shape = self.start();
        for side in ["", "returns"] {
            if !side.is_empty() && !self.expect(side) || !self.expect("(") {
                return false;
            }
            if self.word(0) == "stream" && (self.is_word(1) || self.word(1) == ".") {
                self.at += 1;
            }
            let Some(message) = self.dotted() else {
                return false;
            };
            self.use_of(UseKind::Message, message, scope);
            if !self.expect(")") {
                return false;
            }
        }
        self.file.items[item].detail = self.text[shape..self.end()].to_string();
        self.file.items[item].span.end = self.end();
        if self.word(0) == "{" {
            self.body(item, &mut |parser| {
                let is = parser.word(0) == "option";
                if is {
                    parser.option(scope, None);
                } else {
                    parser.missing("option");
                }
                is
            });
            return true;
        }
        let done = self.expect(";");
        self.file.items[item].span.end = self.end();
        done
    }

    fn import(&mut self) -> bool {
        let from = self.start();
        self.at += 1;
        let public = self.word(0) == "public";
        self.at += usize::from(public || self.word(0) == "weak");
        let Some(token) = self.token(0).filter(|t| t.kind == TokenKind::Text) else {
            self.missing("\"");
            return false;
        };
        self.at += 1;
        let quoted = token.span.of(self.text);
        let path = quoted.trim_matches(['"', '\'']).to_string();
        let start = token.span.start + 1;
        let done = self.expect(";");
        let statement = Span {
            start: from,
            end: self.end(),
        };
        self.file.head = statement.end;
        self.file.imports.push(Import {
            span: Span {
                start,
                end: start + path.len(),
            },
            path,
            public,
            statement,
        });
        done
    }

    fn top(&mut self) -> bool {
        let from = self.start();
        let package = self.file.package.clone();
        match self.word(0) {
            "syntax" | "edition" => {
                self.at += 1;
                if !self.expect("=") {
                    return false;
                }
                if self.token(0).is_some_and(|t| t.kind == TokenKind::Text) {
                    let said = self.word(0).trim_matches(['"', '\'']).to_string();
                    self.file.syntax = Some(said);
                    self.at += 1;
                }
                let done = self.expect(";");
                self.file.head = self.end();
                done
            }
            "import" => self.import(),
            "package" => {
                self.at += 1;
                let Some(name) = self.dotted() else {
                    return false;
                };
                self.file.package = name.of(self.text).to_string();
                let done = self.expect(";");
                if self.file.imports.is_empty() {
                    self.file.head = self.end();
                }
                done
            }
            "option" => {
                self.option(&package, None);
                true
            }
            "message" => self.message(from, &package, None),
            "enum" => self.enumeration(from, &package, None),
            "extend" => self.extend(from, &package, None),
            "service" => self.service(from, &package),
            other => {
                let other = other.to_string();
                let span = self.file.tokens[self.at].span;
                self.mistake("protobuf.unexpected", &other, span);
                false
            }
        }
    }
}

/// Reads `text`, as far as it can be understood.
pub fn parse(text: &str) -> File {
    let mut file = File::default();
    tokenize(text, &mut file);
    let mut parser = Parser {
        text,
        at: 0,
        file,
        failed: None,
    };
    while parser.token(0).is_some() {
        let before = parser.at;
        if parser.take(";") {
            continue;
        }
        if !parser.top() {
            parser.recover();
            parser.at = parser.at.max(before + 1);
        }
    }
    parser.file
}

#[cfg(test)]
#[path = "parse_test.rs"]
mod tests;
