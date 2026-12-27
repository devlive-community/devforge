//! What a C# file declares, read from its tokens; it may be half written.

use std::path::Path;

use devforge_classes::{Decl, Dialect, File, Import, Kind, Local, Param, Span};

use crate::lex::lex;

pub static CSHARP: Dialect = Dialect {
    name: "csharp",
    separator: ".",
    keywords: &[
        "abstract",
        "as",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "checked",
        "class",
        "const",
        "continue",
        "default",
        "delegate",
        "do",
        "else",
        "enum",
        "event",
        "explicit",
        "extern",
        "finally",
        "fixed",
        "for",
        "foreach",
        "get",
        "goto",
        "if",
        "implicit",
        "in",
        "init",
        "interface",
        "internal",
        "is",
        "lock",
        "nameof",
        "namespace",
        "new",
        "operator",
        "out",
        "override",
        "params",
        "partial",
        "private",
        "protected",
        "public",
        "readonly",
        "record",
        "ref",
        "required",
        "return",
        "sealed",
        "set",
        "sizeof",
        "stackalloc",
        "static",
        "struct",
        "switch",
        "throw",
        "try",
        "typeof",
        "unchecked",
        "unsafe",
        "using",
        "var",
        "virtual",
        "volatile",
        "when",
        "where",
        "while",
        "with",
        "yield",
    ],
    scalars: &[
        "bool", "byte", "char", "decimal", "double", "dynamic", "float", "int", "long", "nint",
        "nuint", "object", "sbyte", "short", "string", "uint", "ulong", "ushort", "void",
    ],
    aliases: &[
        ("[]", "System.Array"),
        ("bool", "System.Boolean"),
        ("byte", "System.Byte"),
        ("char", "System.Char"),
        ("decimal", "System.Decimal"),
        ("double", "System.Double"),
        ("float", "System.Single"),
        ("int", "System.Int32"),
        ("long", "System.Int64"),
        ("nint", "System.IntPtr"),
        ("nuint", "System.UIntPtr"),
        ("object", "System.Object"),
        ("sbyte", "System.SByte"),
        ("short", "System.Int16"),
        ("string", "System.String"),
        ("uint", "System.UInt32"),
        ("ulong", "System.UInt64"),
        ("ushort", "System.UInt16"),
    ],
    constants: &["false", "null", "true"],
    this: "this",
    on_object: &[".", "?."],
    on_type: &["."],
    own: &[],
    base: "base",
    bare_members: true,
    bare_calls: false,
    import,
    plain,
};

const MODIFIERS: &[&str] = &[
    "abstract",
    "async",
    "const",
    "extern",
    "file",
    "fixed",
    "internal",
    "new",
    "override",
    "partial",
    "private",
    "protected",
    "public",
    "readonly",
    "ref",
    "required",
    "sealed",
    "static",
    "unsafe",
    "virtual",
    "volatile",
];

/// The namespace of the type `full`, which is what is imported.
fn import(full: &str) -> String {
    let space = full.rsplit_once('.').map_or(full, |(space, _)| space);
    format!("using {space};")
}

/// A comment without its signs, and without the tags of its XML.
fn plain(comment: &str) -> String {
    let inner = comment.trim_start_matches("/*").trim_end_matches("*/");
    let lines = inner.lines().map(|line| {
        let line = line.trim().trim_start_matches('/').trim_start_matches('*');
        line.trim()
    });
    let text = lines.collect::<Vec<_>>().join("\n");
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            rest = &rest[open..];
            break;
        };
        let tag = &rest[open + 1..open + close];
        // `<see cref="Shop.Order"/>`, `<param name="rate">`.
        if let Some((_, named)) = tag.split_once("=\"") {
            let named = named.split('"').next().unwrap_or_default();
            let short = named.rsplit(['.', ':']).next().unwrap_or(named);
            out.push_str(&format!("`{short}`"));
            if tag.starts_with("param") || tag.starts_with("typeparam") {
                out.push_str(": ");
            }
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    let text = out
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines.join("\n")
}

/// What is before a declaration.
#[derive(Debug, Default)]
struct Before {
    modifiers: Vec<String>,
    attributes: Vec<String>,
}

impl Before {
    fn is(&self, modifier: &str) -> bool {
        self.modifiers.iter().any(|m| m == modifier)
    }
}

struct Reader {
    file: File,
    /// Where the first statement outside of any type starts.
    starts: Option<usize>,
}

impl Reader {
    fn at(&self, at: usize) -> &str {
        self.file.at(at)
    }

    fn count(&self) -> usize {
        self.file.tokens.len()
    }

    /// Whether token `at` can name something new.
    fn is_name(&self, at: usize) -> bool {
        let word = self.at(at);
        let contextual = matches!(
            word,
            "async" | "get" | "init" | "partial" | "record" | "required" | "set" | "when" | "where"
        );
        self.file.is_word(at)
            && (contextual || !CSHARP.keywords.contains(&word))
            && !CSHARP.scalars.contains(&word)
            && !CSHARP.constants.contains(&word)
            && !matches!(word, "this" | "base")
    }

    /// The code of tokens `from` up to `to`, with blanks only after commas.
    fn text(&self, from: usize, to: usize) -> String {
        let mut text = String::new();
        for at in from..to {
            text.push_str(self.at(at));
            if self.at(at) == "," {
                text.push(' ');
            }
        }
        text
    }

    /// The token after the type written at `at`.
    fn ty(&self, at: usize) -> Option<usize> {
        let mut at = at;
        while matches!(self.at(at), "ref" | "readonly" | "scoped") {
            at += 1;
        }
        if self.at(at) == "(" {
            // `(int Price, string Name)`.
            let end = self.file.after(at);
            let parts = (at..end).any(|t| self.at(t) == ",");
            at = parts.then_some(end)?;
        } else {
            loop {
                let word = self.at(at);
                if !(self.is_name(at) || CSHARP.scalars.contains(&word) || word == "var") {
                    return None;
                }
                at += 1;
                if self.at(at) == "<" {
                    at = self.file.generic(at)?;
                }
                if !matches!(self.at(at), "." | "::") {
                    break;
                }
                at += 1;
            }
        }
        loop {
            match self.at(at) {
                "?" | "*" => at += 1,
                "[" if (at + 1..self.file.after(at) - 1).all(|t| self.at(t) == ",") => {
                    at = self.file.after(at);
                }
                _ => return Some(at),
            }
        }
    }

    /// The names of the attributes in the brackets at `at`.
    fn attributes(&self, at: usize, names: &mut Vec<String>) {
        let end = self.file.after(at) - 1;
        let mut inner = at + 1;
        // `[return: NotNull]`.
        if self.at(inner + 1) == ":" {
            inner += 2;
        }
        while inner < end {
            let mut name = inner;
            while self.file.is_word(name) && self.at(name + 1) == "." {
                name += 2;
            }
            let word = self.at(name);
            names.push(word.strip_suffix("Attribute").unwrap_or(word).to_string());
            while inner < end && self.at(inner) != "," {
                inner = self.file.after(inner);
            }
            inner += 1;
        }
    }

    /// The first token at or after `at` that is one of `signs`, not looking into brackets.
    fn until(&self, mut at: usize, end: usize, signs: &[&str]) -> usize {
        while at < end && !signs.contains(&self.at(at)) {
            at = self.file.after(at);
        }
        at.min(end)
    }

    fn declare(&self, before: &Before, first: usize, kind: Kind, name: usize, end: usize) -> Decl {
        let start = self.file.span(first).start;
        let last = self.file.span(end.min(self.count().saturating_sub(1))).end;
        let mut decl = Decl::new(kind, self.file.span(name), Span::new(start, last));
        decl.full = self.at(name).to_string();
        decl.hidden = before.is("private") && !before.is("protected");
        decl.guarded = before.is("protected") && !before.is("internal");
        decl.is_static = Some(before.is("static") || before.is("const"));
        decl.attributes.clone_from(&before.attributes);
        decl.doc = self.file.doc_before(start);
        decl
    }

    /// The names in the angle brackets at `at`, and the token after them.
    fn generics(&self, at: usize) -> (Vec<String>, usize) {
        let mut names = Vec::new();
        if self.at(at) != "<" {
            return (names, at);
        }
        let end = self.until(at, self.count(), &[">"]);
        for inner in at + 1..end {
            if self.file.is_word(inner) && matches!(self.at(inner + 1), "," | ">") {
                names.push(self.at(inner).to_string());
            }
        }
        (names, end + 1)
    }

    /// The parameters in the brackets at `open`, known in `scope`, and the type a method is
    /// called on where it is not a member of it.
    fn params(&mut self, open: usize, scope: Span) -> (Vec<Param>, Option<String>) {
        let close = self.file.after(open) - 1;
        let mut params = Vec::new();
        let mut extends = None;
        let mut at = open + 1;
        while at < close {
            while self.at(at) == "[" {
                at = self.file.after(at);
            }
            let mut this = false;
            while matches!(
                self.at(at),
                "this" | "ref" | "out" | "in" | "params" | "scoped" | "readonly"
            ) {
                this |= self.at(at) == "this";
                at += 1;
            }
            if let Some(name) = self
                .ty(at)
                .filter(|name| self.is_name(*name) && *name < close)
            {
                let ty = self.text(at, name);
                self.local(name, scope, Some(ty.clone()));
                if this {
                    extends = Some(ty);
                } else {
                    let name = self.at(name).to_string();
                    params.push(Param { name, ty: Some(ty) });
                }
            }
            at = self.until(at, close, &[","]) + 1;
        }
        (params, extends)
    }

    fn local(&mut self, name: usize, scope: Span, ty: Option<String>) {
        self.file.locals.push(Local {
            name: self.file.span(name),
            scope,
            ty: ty.filter(|ty| ty != "var"),
            value: None,
            element: false,
        });
    }

    /// What is declared in a namespace or a file, from token `at` up to `end`.
    fn all(&mut self, mut at: usize, end: usize) {
        while at < end {
            let first = at;
            let mut before = Before::default();
            at = self.before(at, end, &mut before);
            if self.at(at) == "global" && self.at(at + 1) == "using" {
                at += 1;
            }
            let word = self.at(at).to_string();
            at = match word.as_str() {
                "using" if self.at(at + 1) != "(" => self.using(first, at),
                "namespace" => self.namespace(at, end),
                _ => match self.type_at(&before, first, at, None) {
                    Some(next) => next,
                    None if matches!(word.as_str(), ";" | "}") => at + 1,
                    None => {
                        // Statements outside of any type are the program.
                        self.starts.get_or_insert(first);
                        let to = self.statement(first, end);
                        let whole = Span::new(0, self.file.text.len());
                        self.code(first, to, whole);
                        to
                    }
                },
            }
            .max(first + 1);
        }
    }

    /// The attributes and modifiers at `at`, and the token after them.
    fn before(&self, mut at: usize, end: usize, before: &mut Before) -> usize {
        while at < end {
            let word = self.at(at);
            if word == "[" {
                self.attributes(at, &mut before.attributes);
                at = self.file.after(at);
            } else if MODIFIERS.contains(&word) && !matches!(self.at(at + 1), "(" | "=" | "." | ";")
            {
                before.modifiers.push(word.to_string());
                at += 1;
            } else {
                break;
            }
        }
        at
    }

    /// The token after the statement at `at`: its `;`, or its block and what goes on after it.
    fn statement(&self, at: usize, end: usize) -> usize {
        let to = self.until_statement(at, end);
        (to + 1).min(end)
    }

    fn until_statement(&self, mut at: usize, end: usize) -> usize {
        while at < end {
            match self.at(at) {
                ";" => return at,
                "{" => {
                    let close = self.file.after(at) - 1;
                    // `var x = new Shop { … };` goes on.
                    if !matches!(self.at(close + 1), ";" | "." | "," | ")") {
                        return close;
                    }
                    at = close + 1;
                }
                _ => at = self.file.after(at),
            }
        }
        end
    }

    /// `using System.IO;`, `global using Io = System.IO;` at `at`.
    fn using(&mut self, first: usize, at: usize) -> usize {
        let end = self.until(at, self.count(), &[";"]);
        let mut from = at + 1;
        if self.at(from) == "var" || self.ty(from).is_some_and(|name| self.is_name(name)) {
            // `using var file = …;` in a program without a class.
            self.starts.get_or_insert(first);
            self.code(at, end + 1, Span::new(0, self.file.text.len()));
            return end + 1;
        }
        let fixed = self.at(from) == "static";
        from += usize::from(fixed);
        let mut alias = None;
        if self.at(from + 1) == "=" {
            alias = Some(self.at(from).to_string());
            from += 2;
        }
        let name = Span::new(
            self.file.span(from).start,
            self.file.span(end.saturating_sub(1)).end,
        );
        let statement = Span::new(self.file.span(first).start, self.file.span(end).end);
        // `using ;`, while it is written.
        let name = Span::new(name.start.min(name.end), name.end);
        if !fixed {
            self.file.imports.push(Import {
                alias,
                full: self.text(from, end),
                name,
                statement,
            });
        }
        end + 1
    }

    fn namespace(&mut self, at: usize, end: usize) -> usize {
        let next = self.until(at + 1, end, &["{", ";"]);
        let name = self.text(at + 1, next);
        let start = self.file.span(at).start;
        if self.at(next) == "{" {
            let whole = self.file.qualified(start, &name);
            self.file.namespaces.push((self.file.block(next), whole));
            let after = self.file.after(next);
            let close = if self.file.pairs[next].is_some() {
                after - 1
            } else {
                end
            };
            self.all(next + 1, close);
            return close + 1;
        }
        let rest = Span::new(start, self.file.text.len());
        self.file.namespaces.push((rest, name));
        next + 1
    }

    /// A class or another type at its word `at`; none when there is something else.
    fn type_at(
        &mut self,
        before: &Before,
        first: usize,
        at: usize,
        parent: Option<usize>,
    ) -> Option<usize> {
        let mut name = at + 1;
        let mut kind = match self.at(at) {
            "class" => Kind::Class,
            "struct" => Kind::Struct,
            "interface" => Kind::Interface,
            "enum" => Kind::Enum,
            "record" if self.is_name(at + 1) || matches!(self.at(at + 1), "class" | "struct") => {
                Kind::Class
            }
            "delegate" => return self.delegate(before, first, at, parent),
            _ => return None,
        };
        let record = self.at(at) == "record";
        if record && matches!(self.at(name), "class" | "struct") {
            if self.at(name) == "struct" {
                kind = Kind::Struct;
            }
            name += 1;
        }
        if !self.is_name(name) {
            return None;
        }
        let (generics, mut next) = self.generics(name + 1);
        let count = self.count();
        let brackets = Some(next).filter(|next| self.at(*next) == "(");
        if let Some(open) = brackets {
            next = self.file.after(open);
        }
        let mut bases = Vec::new();
        if self.at(next) == ":" {
            next += 1;
            while let Some(end) = self.ty(next) {
                bases.push(self.text(next, end));
                // `: Base(price)`.
                next = if self.at(end) == "(" {
                    self.file.after(end)
                } else {
                    end
                };
                if self.at(next) != "," {
                    break;
                }
                next += 1;
            }
        }
        let body = self.until(next, count, &["{", ";"]);
        let braces = self.at(body) == "{";
        let close = if braces {
            self.file.after(body) - 1
        } else {
            body
        };
        let closed = !braces || self.file.pairs[body].is_some();
        let close = if closed { close } else { count };
        let mut decl = self.declare(before, first, kind, name, close);
        let start = decl.span.start;
        decl.full = match parent {
            Some(parent) => format!("{}.{}", self.file.decls[parent].full, decl.full),
            None => self.file.qualified(start, &decl.full),
        };
        decl.parent = parent;
        decl.is_static = Some(true);
        decl.generics = generics;
        decl.body = braces.then(|| self.file.block(body));
        if kind == Kind::Enum {
            bases = vec!["global::System.Enum".into()];
        } else if kind != Kind::Interface {
            bases.push("object".into());
        }
        decl.bases = bases;
        let scope = decl.span;
        let index = self.file.decls.len();
        self.file.decls.push(decl);
        if let Some(open) = brackets {
            self.params(open, scope);
            if record {
                self.record_members(open, index);
            }
        }
        if kind == Kind::Enum {
            self.cases(body + 1, close, index);
        } else if braces {
            self.members(body + 1, close, index);
        }
        Some(close + 1)
    }

    /// What is in the brackets after a record's name are properties too.
    fn record_members(&mut self, open: usize, parent: usize) {
        let close = self.file.after(open) - 1;
        let mut at = open + 1;
        while at < close {
            let next = self.until(at, close, &[","]);
            let from = self.before(at, next, &mut Before::default());
            if let Some(name) = self.ty(from).filter(|name| self.is_name(*name)) {
                let mut decl = self.declare(&Before::default(), at, Kind::Property, name, next - 1);
                decl.ty = Some(self.text(from, name));
                decl.parent = Some(parent);
                self.file.decls.push(decl);
            }
            at = next + 1;
        }
    }

    fn delegate(
        &mut self,
        before: &Before,
        first: usize,
        at: usize,
        parent: Option<usize>,
    ) -> Option<usize> {
        let name = self.ty(at + 1).filter(|name| self.is_name(*name))?;
        let end = self.until(name, self.count(), &[";"]);
        let mut decl = self.declare(before, first, Kind::Class, name, end);
        decl.full = match parent {
            Some(parent) => format!("{}.{}", self.file.decls[parent].full, decl.full),
            None => self.file.qualified(decl.span.start, &decl.full),
        };
        decl.parent = parent;
        decl.is_static = Some(true);
        decl.generics = self.generics(name + 1).0;
        decl.bases = vec!["global::System.MulticastDelegate".into()];
        self.file.decls.push(decl);
        Some(end + 1)
    }

    fn cases(&mut self, mut at: usize, end: usize, parent: usize) {
        while at < end {
            let first = at;
            let mut before = Before::default();
            at = self.before(at, end, &mut before);
            let next = self.until(at, end, &[","]);
            if self.file.is_word(at) && at < end {
                let mut decl = self.declare(&before, first, Kind::Case, at, next - 1);
                decl.is_static = Some(true);
                decl.parent = Some(parent);
                self.file.decls.push(decl);
            }
            at = next + 1;
        }
    }

    /// The members of type `parent` from token `at` up to `end`.
    fn members(&mut self, mut at: usize, end: usize, parent: usize) {
        while at < end {
            let first = at;
            let mut before = Before::default();
            at = self.before(at, end, &mut before);
            let open = self.file.decls[parent].kind == Kind::Interface;
            let written = ["public", "internal", "protected", "private"];
            if !open && !written.iter().any(|word| before.is(word)) {
                before.modifiers.push("private".into());
            }
            at = match self.type_at(&before, first, at, Some(parent)) {
                Some(next) => next,
                None => self.member(&before, first, at, end, parent),
            }
            .max(first + 1);
        }
    }

    fn member(
        &mut self,
        before: &Before,
        first: usize,
        mut at: usize,
        end: usize,
        parent: usize,
    ) -> usize {
        if self.at(at) == "event" {
            at += 1;
        }
        let made = self.is_name(at) && self.at(at + 1) == "(";
        let (from, mut name) = if made {
            (at, at)
        } else {
            match self.ty(at) {
                Some(name) => (at, name),
                // `~Shop()`, `implicit operator …`, or something half written.
                None => return self.unnamed(at, end),
            }
        };
        let ty = self.text(from, name);
        // `int IShop.Count`: its last part is its name.
        while self.is_name(name) && self.at(name + 1) == "." {
            name += 2;
        }
        if !self.is_name(name) {
            return self.unnamed(at, end);
        }
        let (generics, next) = self.generics(name + 1);
        if self.at(next) == "(" {
            let head = self.file.after(next);
            // What it is with, and what another constructor is called with.
            let body = self.until(head, end, &["{", "=>", ";"]);
            let last = self.body_end(body, end);
            let kind = if made {
                Kind::Constructor
            } else {
                Kind::Method
            };
            let mut decl = self.declare(before, first, kind, name, last);
            decl.parent = Some(parent);
            decl.ty = (!made).then_some(ty);
            decl.generics = generics;
            decl.body = (self.at(body) == "{").then(|| self.file.block(body));
            let scope = decl.span;
            let index = self.file.decls.len();
            self.file.decls.push(decl);
            let (params, extends) = self.params(next, scope);
            self.file.decls[index].params = params;
            self.file.decls[index].extends = extends;
            self.code(head, last + 1, scope);
            return last + 1;
        }
        let property = matches!(self.at(next), "{" | "=>");
        if property {
            let mut last = self.body_end(next, end);
            // `{ get; } = 1;`.
            if self.at(next) == "{" && self.at(last + 1) == "=" {
                last = self.until(last + 1, end, &[";"]);
            }
            let mut decl = self.declare(before, first, Kind::Property, name, last);
            decl.parent = Some(parent);
            decl.ty = Some(ty);
            decl.body = (self.at(next) == "{").then(|| self.file.block(next));
            let scope = decl.span;
            self.file.decls.push(decl);
            self.code(next, last + 1, scope);
            return last + 1;
        }
        let last = self.until(next, end, &[";", "}"]);
        if !matches!(self.at(next), "=" | ";" | ",") {
            // `Order` alone on its line, while it is written.
            return last.max(at) + 1;
        }
        let kind = if before.is("const") {
            Kind::Constant
        } else {
            Kind::Field
        };
        while self.is_name(name) {
            let mut decl = self.declare(before, first, kind, name, last);
            decl.parent = Some(parent);
            decl.ty = Some(ty.clone());
            self.file.decls.push(decl);
            let next = self.until(name, last, &[","]);
            name = next + 1;
            if next == last {
                break;
            }
        }
        let scope = Span::new(self.file.span(first).start, self.file.span(last).end);
        self.code(next, last + 1, scope);
        last + 1
    }

    /// The last token of the body that starts at `at`.
    fn body_end(&self, at: usize, end: usize) -> usize {
        match self.at(at) {
            "{" if self.file.pairs[at].is_some() => self.file.after(at) - 1,
            "{" => end,
            "=>" => self.until(at, end, &[";"]),
            _ => at.min(end),
        }
    }

    /// A member that has no name: an indexer, an operator, or nothing yet.
    fn unnamed(&mut self, at: usize, end: usize) -> usize {
        let body = self.until(at, end, &["{", "=>", ";"]);
        let last = self.body_end(body, end);
        let scope = Span::new(self.file.span(at).start, self.file.span(last).end);
        if let Some(open) = (at..body).rfind(|t| {
            matches!(self.at(*t), "(" | "[") && self.file.pairs[*t].is_some_and(|pair| pair < body)
        }) {
            self.params(open, scope);
        }
        self.code(body, last + 1, scope);
        last + 1
    }

    /// The variables in the code of tokens `from` up to `to`, known in `scope` or the block they
    /// are in.
    fn code(&mut self, from: usize, to: usize, scope: Span) {
        let to = to.min(self.count());
        let mut blocks: Vec<(usize, Span)> = Vec::new();
        for at in from..to {
            while blocks.last().is_some_and(|(end, _)| *end <= at) {
                blocks.pop();
            }
            let known = blocks.last().map_or(scope, |(_, span)| *span);
            let before = if at > from { self.at(at - 1) } else { "" };
            match self.at(at) {
                "{" => blocks.push((self.file.after(at) - 1, self.file.block(at))),
                "=>" if at > from => self.lambda(at, known),
                _ => {
                    let starts = matches!(
                        before,
                        "" | "{"
                            | "}"
                            | ";"
                            | "("
                            | ","
                            | "using"
                            | "await"
                            | "const"
                            | "out"
                            | "is"
                            | "not"
                            | "and"
                            | "or"
                            | "case"
                            | "=>"
                            | "else"
                            | "ref"
                            | ")"
                    );
                    if starts {
                        self.variable(at, before.to_string().as_str(), known);
                    }
                }
            }
        }
    }

    /// A variable declared at `at`, if one is.
    fn variable(&mut self, at: usize, before: &str, scope: Span) {
        let pattern = matches!(before, "is" | "not" | "and" | "or" | "case" | "out");
        let Some(end) = self.ty(at) else {
            return;
        };
        // `order is Order { Id: 1 } first`.
        let name = if pattern && self.at(end) == "{" {
            self.file.after(end)
        } else {
            end
        };
        if !self.is_name(name) {
            return;
        }
        let next = self.at(name + 1).to_string();
        let fits = match next.as_str() {
            "=" | "in" => true,
            ";" => before != "," && before != "(",
            "," | ")" => pattern || matches!(before, "(" | ","),
            // `int Twice(int x) { … }` in a method.
            "(" => {
                let after = self.file.after(name + 1);
                if matches!(self.at(after), "{" | "=>") && !matches!(before, "(" | ",") {
                    let last = self.body_end(after, self.count());
                    let start = self.file.span(name + 1).start;
                    self.params(name + 1, Span::new(start, self.file.span(last).end));
                }
                false
            }
            _ => pattern,
        };
        if !fits {
            return;
        }
        let ty = self.text(at, end);
        self.local(name, scope, Some(ty));
        let (value, element) = match next.as_str() {
            "=" => (self.file.expression(name + 2), false),
            "in" => {
                // `foreach (var order in orders)`.
                let open = (0..at).rfind(|t| self.at(*t) == "(");
                let close = open.and_then(|open| self.file.pairs[open]);
                (
                    close.map(|close| close - 1).filter(|last| *last > name + 1),
                    true,
                )
            }
            _ => (None, false),
        };
        if let Some(local) = self
            .file
            .locals
            .last_mut()
            .filter(|local| local.ty.is_none())
        {
            local.value = value;
            local.element = element;
        }
    }

    /// The names before the `=>` at `at`, which stand for what the list a method is called on
    /// holds: `orders.Where(order => …)`.
    fn lambda(&mut self, at: usize, scope: Span) {
        let mut names = Vec::new();
        let first = if self.is_name(at - 1) {
            names.push(at - 1);
            at - 1
        } else if self.at(at - 1) == ")" {
            let Some(open) = self.file.pairs[at - 1] else {
                return;
            };
            let alone = |t: usize| {
                self.is_name(t)
                    && matches!(self.at(t - 1), "(" | ",")
                    && matches!(self.at(t + 1), ")" | ",")
            };
            names.extend((open + 1..at - 1).filter(|t| alone(*t)));
            open
        } else {
            return;
        };
        // The call it is given to: `on . Where (`.
        let mut open = first;
        let call = loop {
            let Some(back) = open.checked_sub(1) else {
                break None;
            };
            open = match self.at(back) {
                "(" => break Some(back),
                ")" | "]" | "}" => match self.file.pairs[back] {
                    Some(pair) => pair,
                    None => break None,
                },
                ";" | "{" | "[" => break None,
                _ => back,
            };
        };
        let on = call.and_then(|open| {
            let name = open
                .checked_sub(1)
                .filter(|name| self.file.is_word(*name))?;
            let sign = self.at(name.checked_sub(1)?);
            matches!(sign, "." | "?.")
                .then(|| name.checked_sub(2))
                .flatten()
        });
        // Up to the end of the argument.
        let end = self.until(at + 1, self.count(), &[",", ";", ")", "}"]);
        let known = Span::new(self.file.span(first).start, self.file.span(end).start);
        let known = if known.end > known.start {
            known
        } else {
            scope
        };
        for name in names {
            self.file.locals.push(Local {
                name: self.file.span(name),
                scope: known,
                ty: None,
                value: on,
                element: true,
            });
        }
    }
}

/// What the file at `path` with the text `text` declares, and the line of the first statement
/// outside of any type, counted from 0.
fn parse(path: &Path, text: &str) -> (File, Option<usize>) {
    let mut file = File::new(path, text, lex(text), &CSHARP);
    if text.starts_with('\u{feff}') {
        file.head = 3;
    }
    let mut reader = Reader { file, starts: None };
    let count = reader.count();
    reader.all(0, count);
    let line = |at: usize| {
        let start = reader.file.span(at).start;
        text[..start].matches('\n').count()
    };
    let starts = reader.starts.map(line);
    (reader.file, starts)
}

pub fn read(path: &Path, text: &str) -> File {
    parse(path, text).0
}

/// The line a program starts on, counted from 0, and what it is called.
pub fn starts(path: &Path, text: &str) -> Option<usize> {
    let (file, line) = parse(path, text);
    let main = file.decls.iter().find(|decl| {
        decl.kind == Kind::Method && file.name(decl) == "Main" && decl.is_static == Some(true)
    });
    line.or(main.map(|main| text[..main.name.start].matches('\n').count()))
}

/// The namespaces the file brings into all files of its project.
pub fn everywhere(file: &File) -> impl Iterator<Item = &str> {
    let global = |import: &&Import| {
        import.alias.is_none() && import.statement.of(&file.text).starts_with("global")
    };
    file.imports
        .iter()
        .filter(global)
        .map(|import| import.full.as_str())
}

#[cfg(test)]
#[path = "read_test.rs"]
mod tests;
