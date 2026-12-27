//! What a PHP file declares, read from its tokens; it may be half written.

use std::path::Path;

use devforge_classes::{Decl, Dialect, File, Import, Kind, Local, Param, Span, TokenKind};

use crate::lex::lex;

pub static PHP: Dialect = Dialect {
    name: "php",
    separator: "\\",
    keywords: &[
        "abstract",
        "and",
        "array",
        "as",
        "break",
        "case",
        "catch",
        "class",
        "clone",
        "const",
        "continue",
        "declare",
        "default",
        "do",
        "echo",
        "else",
        "elseif",
        "empty",
        "enddeclare",
        "endfor",
        "endforeach",
        "endif",
        "endswitch",
        "endwhile",
        "enum",
        "exit",
        "extends",
        "final",
        "finally",
        "fn",
        "for",
        "foreach",
        "function",
        "global",
        "goto",
        "if",
        "implements",
        "include",
        "include_once",
        "instanceof",
        "insteadof",
        "interface",
        "isset",
        "list",
        "match",
        "namespace",
        "new",
        "or",
        "print",
        "private",
        "protected",
        "public",
        "readonly",
        "require",
        "require_once",
        "return",
        "switch",
        "throw",
        "trait",
        "try",
        "unset",
        "use",
        "var",
        "while",
        "xor",
        "yield",
    ],
    scalars: &[
        "bool", "callable", "float", "int", "iterable", "mixed", "never", "object", "string",
        "void",
    ],
    aliases: &[],
    constants: &["false", "null", "true"],
    this: "$this",
    on_object: &["->", "?->"],
    on_type: &["::"],
    own: &["self", "static"],
    base: "parent",
    bare_members: false,
    bare_calls: false,
    import: |full| format!("use {full};"),
    plain,
};

const MODIFIERS: &[&str] = &[
    "abstract",
    "final",
    "private",
    "protected",
    "public",
    "readonly",
    "static",
    "var",
];

/// A comment without its signs.
fn plain(comment: &str) -> String {
    let inner = comment.trim_start_matches("/**").trim_start_matches("/*");
    let inner = inner.trim_end_matches("*/");
    let lines = inner.lines().map(|line| {
        let line = line.trim();
        let line = line.trim_start_matches("//").trim_start_matches('#');
        let line = line.trim_start_matches('*');
        line.strip_prefix(' ').unwrap_or(line).trim_end()
    });
    lines.collect::<Vec<_>>().join("\n").trim().to_string()
}

/// The type at the start of `text`: `array<int, Shop>|null $rest`.
fn written(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start();
    let mut depth = 0;
    let end = text.find(|c: char| {
        match c {
            '<' | '(' | '{' => depth += 1,
            '>' | ')' | '}' => depth -= 1,
            _ => {}
        }
        c == '\n' || c.is_whitespace() && depth <= 0
    });
    let (ty, rest) = text.split_at(end.unwrap_or(text.len()));
    (!ty.is_empty() && !ty.starts_with('$')).then_some((ty, rest.trim_start()))
}

/// The type the tag `tag` of a comment says; of the variable `name` where it names one.
fn tagged(doc: &str, tag: &str, name: &str) -> Option<String> {
    doc.lines().find_map(|line| {
        let (ty, rest) = written(line.trim().strip_prefix(tag)?)?;
        let first = rest.split_whitespace().next().unwrap_or_default();
        let about = first.trim_start_matches("...");
        (!about.starts_with('$') || name.is_empty() || about == name).then(|| ty.to_string())
    })
}

/// What is known best: a comment says what is in an array.
fn better(ty: Option<String>, said: Option<String>) -> Option<String> {
    let vague = |ty: &String| {
        let ty = ty.trim_start_matches('?');
        matches!(
            ty,
            "array" | "iterable" | "object" | "mixed" | "Generator" | "\\Generator"
        )
    };
    if ty.as_ref().is_none_or(vague) {
        said.or(ty)
    } else {
        ty
    }
}

#[derive(Debug, Clone, Copy)]
struct Scope {
    /// The token that closes it.
    end: usize,
    decl: Option<usize>,
    /// Whether its members are declared right in it.
    class: bool,
    /// Where variables in it are known, for a function.
    known: Option<Span>,
}

struct Reader {
    file: File,
    scopes: Vec<Scope>,
}

/// What is before a declaration.
#[derive(Debug, Default)]
struct Before {
    start: Option<usize>,
    modifiers: Vec<String>,
    attributes: Vec<String>,
}

impl Reader {
    fn lower(&self, at: usize) -> String {
        self.file.at(at).to_ascii_lowercase()
    }

    fn class(&self) -> Option<usize> {
        let last = self.scopes.last()?;
        last.decl.filter(|_| last.class)
    }

    fn known(&self) -> Span {
        let scopes = self.scopes.iter().rev();
        scopes
            .filter_map(|scope| scope.known)
            .next()
            .unwrap_or(Span::new(0, self.file.text.len()))
    }

    /// The code of tokens `from` up to `to` without blanks.
    fn text(&self, from: usize, to: usize) -> Option<String> {
        let text: String = (from..to).map(|at| self.file.at(at)).collect();
        Some(text).filter(|text| !text.is_empty())
    }

    /// The token that closes the block opened at `at`; past the last without one.
    fn close(&self, at: usize) -> usize {
        self.file
            .pairs
            .get(at)
            .copied()
            .flatten()
            .unwrap_or(self.file.tokens.len())
    }

    fn doc(&self, before: &Before, at: usize) -> String {
        let first = before.start.unwrap_or(at);
        self.file.doc_before(self.file.span(first).start)
    }

    fn declare(&mut self, before: &Before, at: usize, kind: Kind, name: Span, end: usize) -> Decl {
        let start = self.file.span(before.start.unwrap_or(at)).start;
        let mut decl = Decl::new(kind, name, Span::new(start, end));
        let is = |word: &str| before.modifiers.iter().any(|m| m == word);
        decl.hidden = is("private");
        decl.guarded = is("protected");
        decl.is_static = Some(is("static") || matches!(kind, Kind::Constant | Kind::Case));
        decl.attributes.clone_from(&before.attributes);
        decl.doc = self.doc(before, at);
        decl.parent = self.class();
        decl.full = name.of(&self.file.text).to_string();
        decl
    }

    /// Names separated by commas from `at`, and the token after them.
    fn names(&self, mut at: usize) -> (Vec<String>, usize) {
        let mut names = Vec::new();
        while self.file.is_word(at) {
            names.push(self.file.at(at).to_string());
            at += 1;
            if self.file.at(at) != "," {
                break;
            }
            at += 1;
        }
        (names, at)
    }

    /// The parameters in the parentheses at `open`, known in `scope`; those that are properties
    /// too are declared.
    fn params(&mut self, open: usize, scope: Span, doc: &str) -> Vec<Param> {
        let close = self.close(open);
        let mut params = Vec::new();
        let mut at = open + 1;
        while at < close {
            let mut before = Before::default();
            while at < close {
                if self.file.at(at) == "#[" {
                    at = self.file.after(at);
                } else if MODIFIERS.contains(&self.lower(at).as_str()) {
                    before.start.get_or_insert(at);
                    before.modifiers.push(self.lower(at));
                    at += 1;
                } else {
                    break;
                }
            }
            let from = at;
            while at < close
                && self.file.kind(at) != Some(TokenKind::Variable)
                && self.file.at(at) != ","
            {
                at += 1;
            }
            if self.file.kind(at) == Some(TokenKind::Variable) && at < close {
                let name = self.file.span(at);
                let word = self.file.at(at).to_string();
                let to = (from..at)
                    .find(|t| matches!(self.file.at(*t), "&" | "...") && t + 1 == at)
                    .unwrap_or(at);
                let many = self.file.at(at - 1) == "...";
                let mut ty = better(self.text(from, to), tagged(doc, "@param", &word));
                if !before.modifiers.is_empty() {
                    let mut decl = self.declare(&before, at, Kind::Property, name, name.end);
                    decl.ty.clone_from(&ty);
                    decl.doc = String::new();
                    self.file.decls.push(decl);
                }
                if many {
                    ty = ty.map(|ty| format!("{ty}[]"));
                }
                self.file.locals.push(Local {
                    name,
                    scope,
                    ty: ty.clone(),
                    value: None,
                    element: false,
                });
                params.push(Param { name: word, ty });
            }
            while at < close && self.file.at(at) != "," {
                at = self.file.after(at);
            }
            at += 1;
        }
        params
    }

    /// A function, a method, or one without a name, at the word `function` or `fn`.
    fn function(&mut self, before: &Before, at: usize) -> usize {
        let mut next = at + 1;
        if self.file.at(next) == "&" {
            next += 1;
        }
        let name = Some(next).filter(|n| self.file.is_word(*n));
        let open = name.map_or(next, |n| n + 1);
        if self.file.at(open) != "(" {
            return at + 1;
        }
        let mut end = self.close(open) + 1;
        if self.lower(end) == "use" && self.file.at(end + 1) == "(" {
            end = self.close(end + 1) + 1;
        }
        let mut ty = None;
        if self.file.at(end) == ":" {
            let from = end + 1;
            end = from;
            while !matches!(self.file.at(end), "{" | ";" | "=>" | "" | "}" | ")" | ",") {
                end += 1;
            }
            ty = self.text(from, end);
        }
        let body = (self.file.at(end) == "{").then(|| self.file.block(end));
        let last = body.map_or(self.file.span(end).end, |body| body.end);
        let scope = Span::new(self.file.span(open).start, last);
        let Some(name) = name else {
            // It sees what is around it only partly, but completing that does no harm.
            let known = self.known();
            self.params(open, known, "");
            return end;
        };
        let class = self.class();
        let word = self.file.at(name).to_string();
        let kind = match class {
            Some(_) if word.eq_ignore_ascii_case("__construct") => Kind::Constructor,
            Some(_) => Kind::Method,
            None => Kind::Function,
        };
        let mut decl = self.declare(before, at, kind, self.file.span(name), last);
        if class.is_none() {
            decl.full = self.file.qualified(decl.span.start, &word);
        }
        decl.ty = better(ty, tagged(&decl.doc, "@return", ""));
        decl.body = body;
        let index = self.file.decls.len();
        let doc = decl.doc.clone();
        self.file.decls.push(decl);
        let params = self.params(open, scope, &doc);
        self.file.decls[index].params = params;
        if body.is_none() {
            return end;
        }
        self.scopes.push(Scope {
            end: self.close(end),
            decl: Some(index),
            class: false,
            known: Some(scope),
        });
        end + 1
    }

    /// A class, interface, trait or enum at its word, or one without a name after `new`.
    fn type_at(&mut self, before: &Before, at: usize, kind: Kind) -> usize {
        let mut next = at + 1;
        let name = Some(next).filter(|n| {
            self.file.is_word(*n) && !matches!(self.lower(*n).as_str(), "extends" | "implements")
        });
        next += usize::from(name.is_some());
        if name.is_none() && self.file.at(next) == "(" {
            next = self.file.after(next);
        }
        let mut ty = None;
        if self.file.at(next) == ":" {
            ty = Some(self.file.at(next + 1).to_string());
            next += 2;
        }
        let mut bases = Vec::new();
        while matches!(self.lower(next).as_str(), "extends" | "implements") {
            let (names, after) = self.names(next + 1);
            bases.extend(names);
            next = after;
        }
        if self.file.at(next) != "{" {
            return next;
        }
        let body = self.file.block(next);
        let start = self.file.span(at).start;
        let span = name.map_or(Span::new(start, start), |name| self.file.span(name));
        let mut decl = self.declare(before, at, kind, span, body.end);
        decl.parent = None;
        decl.full = match name {
            Some(name) => self.file.qualified(start, self.file.at(name)),
            None => format!("class@{start}"),
        };
        if kind == Kind::Enum {
            bases.push(
                if ty.is_some() {
                    "\\BackedEnum"
                } else {
                    "\\UnitEnum"
                }
                .into(),
            );
        }
        decl.ty = ty;
        decl.bases = bases;
        decl.body = Some(body);
        let index = self.file.decls.len();
        self.file.decls.push(decl);
        self.magic(index, start);
        self.scopes.push(Scope {
            end: self.close(next),
            decl: Some(index),
            class: true,
            known: None,
        });
        next + 1
    }

    /// The properties and methods the comment of class `index` tells of.
    fn magic(&mut self, index: usize, start: usize) {
        let first = self.file.decls[index].span.start;
        let before = |c: &&Span| c.end <= first.min(start);
        let Some(comment) = self.file.comments.iter().rfind(before).copied() else {
            return;
        };
        if self.file.decls[index].doc.is_empty() {
            return;
        }
        let mut at = comment.start;
        let mut found = Vec::new();
        for line in comment.of(&self.file.text).split_inclusive('\n') {
            let tag = line.trim_start().trim_start_matches(['/', '*', ' ']);
            let tags = ["@property-read", "@property-write", "@property", "@method"];
            if let Some(tag) = tags.iter().find(|t| tag.starts_with(**t)) {
                let inner = line.find(tag).unwrap_or_default() + tag.len();
                let said = &line[inner..];
                let (said, is_static) = match said.trim_start().strip_prefix("static ") {
                    Some(said) if *tag == "@method" => (said, true),
                    _ => (said, false),
                };
                if let Some((ty, rest)) = written(said) {
                    let from = at + line.len() - rest.len();
                    let end = rest.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$')));
                    let name = Span::new(from, from + end.unwrap_or(rest.len()));
                    let kind = if *tag == "@method" {
                        Kind::Method
                    } else {
                        Kind::Property
                    };
                    let line = Span::new(
                        at + line.find(tag).unwrap_or_default(),
                        at + line.trim_end().len(),
                    );
                    let mut decl = Decl::new(kind, name, line);
                    decl.full = name.of(&self.file.text).to_string();
                    decl.parent = Some(index);
                    decl.is_static = Some(is_static);
                    decl.ty = Some(ty.to_string());
                    found.push(decl);
                }
            }
            at += line.len();
        }
        self.file.decls.extend(
            found
                .into_iter()
                .filter(|decl| decl.name.start < decl.name.end),
        );
    }

    /// `use A\B as C, D\{E, F};` at the word `use`.
    fn imports(&mut self, at: usize) -> usize {
        let mut end = at + 1;
        while !matches!(self.file.at(end), ";" | "" | "?>") {
            end += 1;
        }
        let statement = Span::new(self.file.span(at).start, self.file.span(end).end);
        let mut next = at + 1;
        // Functions and constants are not looked up through it.
        if matches!(self.lower(next).as_str(), "function" | "const") {
            return end;
        }
        let mut prefix = String::new();
        while next < end {
            if self.file.is_word(next) {
                let word = self.file.at(next).trim_start_matches('\\');
                if self.file.at(next + 1) == "{" {
                    prefix = word.to_string();
                    next += 2;
                    continue;
                }
                let full = format!("{prefix}{word}");
                let name = self.file.span(next);
                let mut alias = full.rsplit('\\').next().unwrap_or_default().to_string();
                if self.lower(next + 1) == "as" {
                    alias = self.file.at(next + 2).to_string();
                    next += 2;
                }
                self.file.imports.push(Import {
                    alias: Some(alias),
                    full,
                    name,
                    statement,
                });
            }
            next += 1;
        }
        self.file.head = statement.end;
        end
    }

    fn namespace(&mut self, at: usize) -> usize {
        let named = self.file.is_word(at + 1);
        let name = if named {
            self.file.at(at + 1).to_string()
        } else {
            String::new()
        };
        let next = at + 1 + usize::from(named);
        let start = self.file.span(at).start;
        if self.file.at(next) == "{" {
            let block = self.file.block(next);
            self.file.namespaces.push((block, name));
            self.file.head = self.file.span(next).end;
            return next + 1;
        }
        if self.file.at(next) == ";" {
            if let Some((last, _)) = self.file.namespaces.last_mut() {
                last.end = last.end.min(start);
            }
            let rest = Span::new(start, self.file.text.len());
            self.file.namespaces.push((rest, name));
            self.file.head = self.file.span(next).end;
        }
        next
    }

    /// A property, constant or case in the class around, whose modifiers were read.
    fn member(&mut self, before: &Before, at: usize) -> usize {
        let word = self.lower(at);
        let class = self.class();
        if word == "case" || word == "const" {
            // A constant may have a type before its name.
            let mut name = at + 1;
            while word == "const" && self.file.is_word(name + 1) {
                name += 1;
            }
            if self.file.is_word(name) {
                let kind = if word == "case" {
                    Kind::Case
                } else {
                    Kind::Constant
                };
                let mut end = name + 1;
                while !matches!(self.file.at(end), ";" | "" | "}" | ",") {
                    end = self.file.after(end);
                }
                let last = self.file.span(end).end;
                let mut decl = self.declare(before, at, kind, self.file.span(name), last);
                decl.ty = self.text(at + 1, name);
                if class.is_none() {
                    decl.full = self.file.qualified(last, &decl.full);
                }
                self.file.decls.push(decl);
                return end;
            }
            return at + 1;
        }
        // `Type $name`.
        let mut name = at;
        while self.file.is_word(name) || matches!(self.file.at(name), "?" | "|" | "&" | "(" | ")") {
            name += 1;
        }
        if self.file.kind(name) != Some(TokenKind::Variable) {
            return at + 1;
        }
        let mut end = name + 1;
        while !matches!(self.file.at(end), ";" | "" | "}" | "{") {
            end = self.file.after(end);
        }
        let hooks = self.file.at(end) == "{";
        let last = if hooks {
            self.file.block(end).end
        } else {
            self.file.span(end).end
        };
        let mut decl = self.declare(before, at, Kind::Property, self.file.span(name), last);
        decl.ty = better(self.text(at, name), tagged(&decl.doc, "@var", ""));
        self.file.decls.push(decl);
        if hooks {
            self.scopes.push(Scope {
                end: self.close(end),
                decl: class,
                class: false,
                known: Some(self.file.block(end)),
            });
        }
        end + 1
    }

    fn variable(&mut self, at: usize) {
        if at > 0 && matches!(self.file.at(at - 1), "::" | "->" | "?->") {
            return;
        }
        let name = self.file.span(at);
        let scope = self.known();
        let mut local = Local {
            name,
            scope,
            ty: None,
            value: None,
            element: false,
        };
        let before = if at > 0 {
            self.lower(at - 1)
        } else {
            String::new()
        };
        if self.file.at(at + 1) == "=" {
            local.value = self.file.expression(at + 2);
            // `/** @var Shop $shop */` before it.
            let said = tagged(&self.file.doc_before(name.start), "@var", self.file.at(at));
            local.ty = said;
        } else if before == "as" || before == "=>" {
            local.value = self.looped(at);
            local.element = true;
        } else if at > 1 && self.file.is_word(at - 1) {
            // `catch (Problem $problem)`.
            let mut from = at - 1;
            while from > 0 && (self.file.is_word(from - 1) || self.file.at(from - 1) == "|") {
                from -= 1;
            }
            if from > 1 && self.file.at(from - 1) == "(" && self.lower(from - 2) == "catch" {
                local.ty = self.text(from, at);
            }
        }
        self.file.locals.push(local);
    }

    /// The last token of what `foreach (… as` goes over, for the variable at `at`.
    fn looped(&self, at: usize) -> Option<usize> {
        let mut back = at.checked_sub(1)?;
        while self.lower(back) != "as" {
            if matches!(self.file.at(back), ";" | "{" | "}" | "(" | "[") {
                return None;
            }
            back = back.checked_sub(1)?;
        }
        back.checked_sub(1)
    }

    fn read(&mut self) {
        let mut before = Before::default();
        let mut at = 0;
        while at < self.file.tokens.len() {
            while self.scopes.last().is_some_and(|scope| scope.end <= at) {
                self.scopes.pop();
            }
            let word = self.lower(at);
            let previous = if at > 0 {
                self.lower(at - 1)
            } else {
                String::new()
            };
            let member = matches!(previous.as_str(), "->" | "?->" | "::");
            let class = self.scopes.last().is_some_and(|scope| scope.class);
            let is_word = self.file.is_word(at) && !member;
            let declares = is_word && self.file.is_word(at + 1);
            let next = match word.as_str() {
                "#[" => {
                    before.start.get_or_insert(at);
                    let end = self.close(at);
                    let mut inner = at + 1;
                    while inner < end {
                        if self.file.is_word(inner) {
                            let name = self.file.at(inner);
                            let name = name.rsplit('\\').next().unwrap_or(name);
                            before.attributes.push(name.to_string());
                        }
                        while inner < end && self.file.at(inner) != "," {
                            inner = self.file.after(inner);
                        }
                        inner += 1;
                    }
                    at = self.file.after(at);
                    continue;
                }
                word if is_word && MODIFIERS.contains(&word) && self.file.at(at + 1) != "::" => {
                    before.start.get_or_insert(at);
                    before.modifiers.push(word.to_string());
                    at += 1;
                    continue;
                }
                "namespace" if is_word => self.namespace(at),
                "use" if is_word && class => {
                    let (names, end) = self.names(at + 1);
                    if let Some(class) = self.class() {
                        self.file.decls[class].bases.extend(names);
                    }
                    // `{ A::b insteadof C; }` declares nothing.
                    if self.file.at(end) == "{" {
                        self.file.after(end)
                    } else {
                        end
                    }
                }
                "use" if is_word && self.scopes.is_empty() && previous != ")" => self.imports(at),
                "class" if is_word && (declares || previous == "new") => {
                    self.type_at(&before, at, Kind::Class)
                }
                "interface" if declares => self.type_at(&before, at, Kind::Interface),
                "trait" if declares => self.type_at(&before, at, Kind::Trait),
                "enum" if declares => self.type_at(&before, at, Kind::Enum),
                "function" | "fn" if is_word => self.function(&before, at),
                "const" if is_word => self.member(&before, at),
                _ if class && self.file.at(at) != "}" => self.member(&before, at),
                _ if self.file.kind(at) == Some(TokenKind::Variable) => {
                    self.variable(at);
                    at + 1
                }
                _ => at + 1,
            };
            before = Before::default();
            at = next.max(at + 1);
        }
    }
}

/// What the file at `path` with the text `text` declares.
pub fn read(path: &Path, text: &str) -> File {
    let mut file = File::new(path, text, lex(text), &PHP);
    // Imports go after the opening tag, and after what has to be first.
    if let Some((tag, _)) = file
        .extra
        .iter()
        .find(|(span, _)| span.of(text).starts_with("<?"))
    {
        file.head = tag.end;
    }
    if file.at(0) == "declare" && file.at(file.after(1)) == ";" {
        file.head = file.span(file.after(1)).end;
    }
    let mut reader = Reader {
        file,
        scopes: Vec::new(),
    };
    reader.read();
    reader.file
}

/// The first line that does something by itself when the file is run, counted from 0. Reading
/// other files is something only in a file that declares nothing.
pub fn starts(file: &File) -> Option<usize> {
    let line = |at: usize| file.text[..file.span(at).start].matches('\n').count();
    let mut reads = None;
    let mut at = 0;
    while at < file.tokens.len() {
        let span = file.span(at);
        let end = file
            .decls
            .iter()
            .map(|decl| decl.span)
            .chain(file.imports.iter().map(|import| import.statement))
            .find(|around| around.holds(span))
            .map(|around| around.end);
        if let Some(end) = end {
            at = file.tokens.partition_point(|token| token.span.start < end);
            continue;
        }
        let word = file.at(at).to_ascii_lowercase();
        match word.as_str() {
            "declare" | "namespace" | "require" | "require_once" | "include" | "include_once" => {
                if word.starts_with("require") || word.starts_with("include") {
                    reads.get_or_insert(line(at));
                }
                at += 1;
                while !matches!(file.at(at), ";" | "{" | "") {
                    at += 1;
                }
                at += 1;
            }
            ";" | "}" | "?>" => at += 1,
            _ => return Some(line(at)),
        }
    }
    reads.filter(|_| file.decls.is_empty())
}

#[cfg(test)]
#[path = "read_test.rs"]
mod tests;
