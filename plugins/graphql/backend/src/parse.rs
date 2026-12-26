//! GraphQL documents, both schemas and operations, read into a tree as far as they can be
//! understood.

use serde::Serialize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
    Name,
    Number,
    Text,
    Sign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// `[Item!]!`: the name in it, and how it is written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TypeRef {
    pub name: Span,
    pub span: Span,
    /// Whether a value has to be given.
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: Span,
    pub span: Span,
    pub ty: TypeRef,
    pub args: Vec<Field>,
    pub default: Option<Value>,
    pub directives: Vec<Applied>,
    pub about: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Object,
    Interface,
    Input,
    Enum,
    Union,
    Scalar,
}

/// A type a schema declares or, with `extends`, adds to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeDef {
    pub kind: Kind,
    pub extends: bool,
    pub name: Span,
    pub span: Span,
    pub body: Option<Span>,
    /// The interfaces of an object, or the members of a union.
    pub others: Vec<Span>,
    /// Its fields, or the values of an enum.
    pub fields: Vec<Field>,
    pub directives: Vec<Applied>,
    pub about: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectiveDef {
    pub name: Span,
    pub span: Span,
    pub args: Vec<Field>,
    pub about: String,
}

/// A directive where it is used, its name without the `@`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub name: Span,
    pub args: Args,
}

/// What is between `(` and `)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Args {
    pub body: Option<Span>,
    pub given: Vec<(Span, Value)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// `$name`, without the `$`.
    Variable(Span),
    /// A value of an enum, `true`, `false` or `null`.
    Name(Span),
    /// A number or a text.
    Plain(Span),
    List {
        body: Span,
        items: Vec<Value>,
    },
    Object {
        body: Span,
        given: Vec<(Span, Value)>,
    },
    /// Nothing has been written yet.
    Missing(usize),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub body: Span,
    pub items: Vec<Selected>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selected {
    Field {
        alias: Option<Span>,
        name: Span,
        args: Args,
        directives: Vec<Applied>,
        selection: Option<Selection>,
    },
    Spread {
        name: Span,
        directives: Vec<Applied>,
    },
    Inline {
        on: Option<Span>,
        directives: Vec<Applied>,
        selection: Selection,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    /// Without the `$`.
    pub name: Span,
    pub ty: TypeRef,
    pub default: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    /// `query`, `mutation` or `subscription`; `None` for one that begins with its brace.
    pub kind: Option<Span>,
    pub name: Option<Span>,
    pub span: Span,
    pub variables: Vec<Variable>,
    /// Between the parentheses of the variables.
    pub declared: Option<Span>,
    pub directives: Vec<Applied>,
    pub selection: Selection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment {
    pub name: Span,
    pub on: Span,
    pub span: Span,
    pub directives: Vec<Applied>,
    pub selection: Selection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Definition {
    Type(TypeDef),
    Directive(DirectiveDef),
    /// `schema { query: Root }`: each operation and the type it starts at.
    Schema {
        span: Span,
        roots: Vec<(Span, Span)>,
    },
    Operation(Operation),
    Fragment(Fragment),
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
    pub definitions: Vec<Definition>,
    pub mistakes: Vec<Mistake>,
}

fn tokenize(text: &str, file: &mut File) {
    let bytes = text.as_bytes();
    let until = |mut end: usize, more: &dyn Fn(u8) -> bool| {
        while bytes.get(end).is_some_and(|b| more(*b)) {
            end += 1;
        }
        end
    };
    let mut at = if text.starts_with('\u{feff}') { 3 } else { 0 };
    while let Some(&byte) = bytes.get(at) {
        let start = at;
        let mut open = None;
        let kind = match byte {
            b if b.is_ascii_whitespace() || b == b',' => {
                at += 1;
                continue;
            }
            b'#' => {
                at = until(at, &|b| b != b'\n' && b != b'\r');
                file.comments.push(Span { start, end: at });
                continue;
            }
            b'"' if text[at..].starts_with("\"\"\"") => {
                at += 3;
                loop {
                    match text[at..].find("\"\"\"") {
                        Some(close) if text[at..at + close].ends_with('\\') => at += close + 3,
                        Some(close) => {
                            at += close + 3;
                            break;
                        }
                        None => {
                            at = text.len();
                            open = Some("\"\"\"");
                            break;
                        }
                    }
                }
                TokenKind::Text
            }
            b'"' => {
                at += 1;
                while bytes.get(at).is_some_and(|b| *b != b'"' && *b != b'\n') {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                at = at.min(text.len());
                while !text.is_char_boundary(at) {
                    at += 1;
                }
                if bytes.get(at) == Some(&b'"') {
                    at += 1;
                } else {
                    open = Some("\"");
                }
                TokenKind::Text
            }
            b if b.is_ascii_digit() || b == b'-' => {
                at = until(at + 1, &|b| {
                    b.is_ascii_alphanumeric() || b"+-.".contains(&b)
                });
                TokenKind::Number
            }
            b if b.is_ascii_alphabetic() || b == b'_' => {
                at = until(at, &|b| b.is_ascii_alphanumeric() || b == b'_');
                TokenKind::Name
            }
            b'.' if text[at..].starts_with("...") => {
                at += 3;
                TokenKind::Sign
            }
            _ => {
                at += text[at..].chars().next().map_or(1, char::len_utf8);
                TokenKind::Sign
            }
        };
        let span = Span { start, end: at };
        file.tokens.push(Token { kind, span });
        if let Some(name) = open {
            file.mistakes.push(Mistake {
                span: Span {
                    start,
                    end: start + name.len(),
                },
                key: "graphql.open",
                name: name.into(),
            });
        }
    }
}

/// What a description says, without its quotes and the indentation of its block.
fn described(text: &str) -> String {
    let Some(block) = text.strip_prefix("\"\"\"") else {
        return text.trim_matches('"').to_string();
    };
    let block = block.strip_suffix("\"\"\"").unwrap_or(block);
    let indent = block
        .lines()
        .skip(1)
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let lines = block.lines().enumerate().map(|(at, line)| {
        let line = if at == 0 {
            line.trim_start()
        } else {
            line.get(indent..).unwrap_or("")
        };
        line.trim_end()
    });
    lines.collect::<Vec<_>>().join("\n").trim().to_string()
}

/// How deep selections and values are followed.
const MAX_DEPTH: usize = 100;

struct Parser<'t> {
    text: &'t str,
    at: usize,
    depth: usize,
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

    fn is(&self, kind: TokenKind) -> bool {
        self.token(0).is_some_and(|t| t.kind == kind)
    }

    /// The end of what was read.
    fn end(&self) -> usize {
        let read = self.at.min(self.file.tokens.len());
        read.checked_sub(1)
            .map_or(0, |at| self.file.tokens[at].span.end)
    }

    fn start(&self) -> usize {
        self.token(0).map_or(self.text.len(), |t| t.span.start)
    }

    fn next(&mut self) -> Option<Span> {
        let span = self.token(0)?.span;
        self.at += 1;
        Some(span)
    }

    fn take(&mut self, sign: &str) -> bool {
        let is = self.token(0).is_some() && self.word(0) == sign;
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

    /// Says that `what` is missing after what was read.
    fn missing(&mut self, what: &str) {
        if self.failed == Some(self.at) {
            return;
        }
        self.failed = Some(self.at);
        let read = self.at.min(self.file.tokens.len());
        let before = read.checked_sub(1).map(|at| self.file.tokens[at].span);
        let first = Span {
            start: 0,
            end: self.text.len().min(1),
        };
        let key = if what == "name" {
            "graphql.no-name"
        } else {
            "graphql.missing"
        };
        self.mistake(key, what, before.unwrap_or(first));
    }

    fn unexpected(&mut self) {
        let at = self.at;
        if let Some(span) = self.next()
            && self.failed != Some(at)
        {
            let word = span.of(self.text).to_string();
            self.mistake("graphql.unexpected", &word, span);
        }
    }

    fn expect(&mut self, sign: &str) -> bool {
        let is = self.take(sign);
        if !is {
            self.missing(sign);
        }
        is
    }

    fn name(&mut self) -> Option<Span> {
        if self.is(TokenKind::Name) {
            return self.next();
        }
        self.missing("name");
        None
    }

    /// Reads what is between `open` and `close`, with `each` as often as something is left;
    /// the inside. `None` when it does not begin.
    fn between(
        &mut self,
        open: &str,
        close: &str,
        each: &mut dyn FnMut(&mut Self),
    ) -> Option<Span> {
        if self.word(0) != open {
            return None;
        }
        let opened = self.next()?;
        let mut inside = Span {
            start: opened.end,
            end: self.text.len(),
        };
        while self.token(0).is_some() && self.word(0) != close {
            // Something bracketed around this ends, or another definition begins at the margin.
            let ends = matches!(self.word(0), "}" | ")" | "]") || self.begins_definition();
            if ends {
                break;
            }
            let before = self.at;
            each(self);
            if self.at == before {
                self.unexpected();
            }
        }
        inside.end = self.start();
        if !self.take(close) {
            // What the cursor is in ends where the next thing begins.
            self.mistake("graphql.open", close, opened);
        }
        Some(inside)
    }

    /// Whether a definition begins here, at the start of a line, whatever is not closed yet.
    fn begins_definition(&self) -> bool {
        let start = self.start();
        let margin = start == 0 || self.text[..start].ends_with('\n');
        let next = self.token(1).map(|t| t.kind);
        margin
            && next == Some(TokenKind::Name)
            && matches!(
                self.word(0),
                "type"
                    | "interface"
                    | "input"
                    | "enum"
                    | "union"
                    | "scalar"
                    | "extend"
                    | "query"
                    | "mutation"
                    | "subscription"
                    | "fragment"
            )
    }

    fn value(&mut self) -> Value {
        self.depth += 1;
        let value = self.value_inside();
        self.depth -= 1;
        value
    }

    fn value_inside(&mut self) -> Value {
        if self.depth > MAX_DEPTH {
            return Value::Missing(self.start());
        }
        let Some(token) = self.token(0) else {
            self.missing("value");
            return Value::Missing(self.end());
        };
        match (token.kind, token.span.of(self.text)) {
            (TokenKind::Sign, "$") => {
                self.at += 1;
                match self.name() {
                    Some(name) => Value::Variable(name),
                    None => Value::Variable(Span {
                        start: self.end(),
                        end: self.end(),
                    }),
                }
            }
            // The next argument, before this one has a value.
            (TokenKind::Name, _) if self.word(1) == ":" => {
                self.missing("value");
                Value::Missing(self.end())
            }
            (TokenKind::Name, _) => {
                self.at += 1;
                Value::Name(token.span)
            }
            (TokenKind::Sign, "[") => {
                let mut items = Vec::new();
                let body = self.between("[", "]", &mut |parser| items.push(parser.value()));
                Value::List {
                    body: body.unwrap_or_default(),
                    items,
                }
            }
            (TokenKind::Sign, "{") => {
                let mut given = Vec::new();
                let body = self.between("{", "}", &mut |parser| parser.given(&mut given));
                Value::Object {
                    body: body.unwrap_or_default(),
                    given,
                }
            }
            (TokenKind::Sign, _) => {
                self.missing("value");
                Value::Missing(self.end())
            }
            _ => {
                self.at += 1;
                Value::Plain(token.span)
            }
        }
    }

    /// `name: value`
    fn given(&mut self, given: &mut Vec<(Span, Value)>) {
        let Some(name) = self.name() else {
            return;
        };
        let value = if self.expect(":") {
            self.value()
        } else {
            Value::Missing(self.end())
        };
        given.push((name, value));
    }

    fn args(&mut self) -> Args {
        let mut given = Vec::new();
        let body = self.between("(", ")", &mut |parser| parser.given(&mut given));
        Args { body, given }
    }

    fn directives(&mut self) -> Vec<Applied> {
        let mut found = Vec::new();
        while self.take("@") {
            let end = self.end();
            let name = self.name().unwrap_or(Span { start: end, end });
            let args = self.args();
            found.push(Applied { name, args });
        }
        found
    }

    fn type_ref(&mut self) -> TypeRef {
        let start = self.start();
        let mut lists = 0;
        while self.take("[") {
            lists += 1;
        }
        let end = self.end();
        let name = self.name().unwrap_or(Span { start: end, end });
        let mut required = self.take("!");
        for _ in 0..lists {
            if !self.expect("]") {
                break;
            }
            required = self.take("!");
        }
        TypeRef {
            name,
            span: Span {
                start: start.min(self.end()),
                end: self.end(),
            },
            required,
        }
    }

    fn selection(&mut self) -> Option<Selection> {
        if self.depth > MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let mut items = Vec::new();
        let body = self.between("{", "}", &mut |parser| items.extend(parser.selected()));
        self.depth -= 1;
        Some(Selection { body: body?, items })
    }

    fn selected(&mut self) -> Option<Selected> {
        if self.take("...") {
            let on = self.word(0) == "on";
            if self.is(TokenKind::Name) && !on {
                let name = self.next()?;
                let directives = self.directives();
                return Some(Selected::Spread { name, directives });
            }
            let end = self.start().min(self.end() + 1);
            self.at += usize::from(on);
            let on = on.then(|| self.name().unwrap_or(Span { start: end, end }));
            let directives = self.directives();
            let selection = self.selection().unwrap_or_else(|| {
                self.missing("{");
                Selection::default()
            });
            return Some(Selected::Inline {
                on,
                directives,
                selection,
            });
        }
        if !self.is(TokenKind::Name) {
            return None;
        }
        let first = self.next()?;
        let (alias, name) = if self.take(":") {
            let end = self.end();
            (Some(first), self.name().unwrap_or(Span { start: end, end }))
        } else {
            (None, first)
        };
        Some(Selected::Field {
            alias,
            name,
            args: self.args(),
            directives: self.directives(),
            selection: self.selection(),
        })
    }

    fn about(&mut self) -> String {
        if !self.is(TokenKind::Text) {
            return String::new();
        }
        let text = self.next().map(|span| span.of(self.text));
        described(text.unwrap_or_default())
    }

    /// A field, an argument or an input field.
    fn field(&mut self, fields: &mut Vec<Field>) {
        let about = self.about();
        let Some(name) = self.name() else {
            return;
        };
        let mut args = Vec::new();
        self.between("(", ")", &mut |parser| parser.field(&mut args));
        let ty = if self.expect(":") {
            self.type_ref()
        } else {
            TypeRef::default()
        };
        let default = self.take("=").then(|| self.value());
        let directives = self.directives();
        let end = self.end();
        fields.push(Field {
            name,
            span: Span {
                start: name.start,
                end,
            },
            ty,
            args,
            default,
            directives,
            about,
        });
    }

    fn enum_value(&mut self, fields: &mut Vec<Field>) {
        let about = self.about();
        let Some(name) = self.name() else {
            return;
        };
        let directives = self.directives();
        let end = self.end();
        fields.push(Field {
            name,
            span: Span {
                start: name.start,
                end,
            },
            ty: TypeRef::default(),
            args: Vec::new(),
            default: None,
            directives,
            about,
        });
    }

    fn type_def(&mut self, from: usize, kind: Kind, extends: bool, about: String) {
        self.at += 1;
        let Some(name) = self.name() else {
            return;
        };
        let mut others = Vec::new();
        if matches!(kind, Kind::Object | Kind::Interface) && self.take("implements") {
            self.take("&");
            loop {
                others.extend(self.name());
                if !self.take("&") && !self.is(TokenKind::Name) {
                    break;
                }
            }
        }
        let directives = self.directives();
        if kind == Kind::Union && self.take("=") {
            self.take("|");
            loop {
                others.extend(self.name());
                if !self.take("|") {
                    break;
                }
            }
        }
        let mut fields = Vec::new();
        let body = match kind {
            Kind::Union | Kind::Scalar => None,
            Kind::Enum => self.between("{", "}", &mut |parser| parser.enum_value(&mut fields)),
            _ => self.between("{", "}", &mut |parser| parser.field(&mut fields)),
        };
        let span = Span {
            start: from,
            end: self.end(),
        };
        self.file.definitions.push(Definition::Type(TypeDef {
            kind,
            extends,
            name,
            span,
            body,
            others,
            fields,
            directives,
            about,
        }));
    }

    fn directive_def(&mut self, from: usize, about: String) {
        self.at += 1;
        if !self.expect("@") {
            return;
        }
        let Some(name) = self.name() else {
            return;
        };
        let mut args = Vec::new();
        self.between("(", ")", &mut |parser| parser.field(&mut args));
        self.take("repeatable");
        if self.expect("on") {
            self.take("|");
            while self.name().is_some() && self.take("|") {}
        }
        let span = Span {
            start: from,
            end: self.end(),
        };
        self.file
            .definitions
            .push(Definition::Directive(DirectiveDef {
                name,
                span,
                args,
                about,
            }));
    }

    fn schema(&mut self, from: usize) {
        self.at += 1;
        self.directives();
        let mut roots = Vec::new();
        self.between("{", "}", &mut |parser| {
            let Some(operation) = parser.name() else {
                return;
            };
            if parser.expect(":")
                && let Some(ty) = parser.name()
            {
                roots.push((operation, ty));
            }
        });
        let span = Span {
            start: from,
            end: self.end(),
        };
        self.file
            .definitions
            .push(Definition::Schema { span, roots });
    }

    fn operation(&mut self, from: usize) {
        let kind = (self.word(0) != "{").then(|| self.next()).flatten();
        let named = kind.is_some() && self.is(TokenKind::Name);
        let name = named.then(|| self.next()).flatten();
        let mut variables = Vec::new();
        let declared = self.between("(", ")", &mut |parser| {
            if !parser.expect("$") {
                return;
            }
            let Some(name) = parser.name() else {
                return;
            };
            let ty = if parser.expect(":") {
                parser.type_ref()
            } else {
                TypeRef::default()
            };
            let default = parser.take("=").then(|| parser.value());
            parser.directives();
            variables.push(Variable { name, ty, default });
        });
        let directives = self.directives();
        let selection = self.selection().unwrap_or_else(|| {
            self.missing("{");
            Selection::default()
        });
        let span = Span {
            start: from,
            end: self.end(),
        };
        self.file.definitions.push(Definition::Operation(Operation {
            kind,
            name,
            span,
            variables,
            declared,
            directives,
            selection,
        }));
    }

    fn fragment(&mut self, from: usize) {
        self.at += 1;
        let Some(name) = self.name() else {
            return;
        };
        self.expect("on");
        let end = self.start().min(self.end() + 1);
        let on = self.name().unwrap_or(Span { start: end, end });
        let directives = self.directives();
        let selection = self.selection().unwrap_or_else(|| {
            self.missing("{");
            Selection::default()
        });
        let span = Span {
            start: from,
            end: self.end(),
        };
        self.file.definitions.push(Definition::Fragment(Fragment {
            name,
            on,
            span,
            directives,
            selection,
        }));
    }

    fn definition(&mut self) {
        let about = self.about();
        let from = self.start();
        let extends = self.take("extend");
        let kind = match self.word(0) {
            "type" => Kind::Object,
            "interface" => Kind::Interface,
            "input" => Kind::Input,
            "enum" => Kind::Enum,
            "union" => Kind::Union,
            "scalar" => Kind::Scalar,
            "schema" => return self.schema(from),
            "directive" => return self.directive_def(from, about),
            "query" | "mutation" | "subscription" | "{" if !extends => return self.operation(from),
            "fragment" if !extends => return self.fragment(from),
            _ => return self.unexpected(),
        };
        self.type_def(from, kind, extends, about);
    }
}

/// Reads `text`, as far as it can be understood.
pub fn parse(text: &str) -> File {
    let mut file = File::default();
    tokenize(text, &mut file);
    let mut parser = Parser {
        text,
        at: 0,
        depth: 0,
        file,
        failed: None,
    };
    while parser.token(0).is_some() {
        let before = parser.at;
        parser.definition();
        if parser.at == before {
            parser.unexpected();
        }
    }
    parser.file
}

#[cfg(test)]
#[path = "parse_test.rs"]
mod tests;
