//! What a Ruby file declares, read from its tokens; it may be half written.

use std::path::Path;
use std::sync::Arc;

use devforge_classes::dynamic::{self, DEPTH, Meant, Names};
use devforge_classes::{Decl, Dialect, File, Found, Kind, Local, Param, Span, TokenKind, World};

use crate::lex::lex;

pub static RUBY: Dialect = Dialect {
    name: "ruby",
    separator: "::",
    keywords: &[
        "alias", "and", "begin", "break", "case", "class", "def", "defined?", "do", "else",
        "elsif", "end", "ensure", "for", "if", "in", "module", "next", "not", "or", "redo",
        "rescue", "retry", "return", "super", "then", "undef", "unless", "until", "when", "while",
        "yield",
    ],
    scalars: &[],
    aliases: &[],
    constants: &["false", "nil", "true"],
    this: "self",
    on_object: &[".", "&."],
    on_type: &["::"],
    own: &[],
    base: "super",
    bare_members: false,
    bare_calls: true,
    import: |full| full.to_string(),
    plain,
};

/// A comment without its signs.
fn plain(comment: &str) -> String {
    let lines = comment.lines().filter(|line| {
        !matches!(line.trim(), "=begin" | "=end") && !line.contains("frozen_string_literal:")
    });
    let lines = lines.map(|line| {
        let line = line.trim().trim_start_matches('#');
        line.strip_prefix(' ').unwrap_or(line).trim_end()
    });
    lines.collect::<Vec<_>>().join("\n").trim().to_string()
}

/// The class in the brackets after `tag` of a comment, as YARD has it: `@return [Order, nil]`.
fn tagged(doc: &str, tag: &str) -> Option<String> {
    let line = doc.lines().find_map(|line| line.trim().strip_prefix(tag))?;
    let inner = line.split_once('[')?.1;
    let end = inner.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | ':')))?;
    let class = &inner[..end];
    class
        .starts_with(char::is_uppercase)
        .then(|| class.to_string())
}

/// What `end` closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    /// A class or module, by its declaration.
    Type(usize),
    /// `class << self`.
    Own,
    Method(usize),
    /// A loop, whose `do` opens nothing more.
    Loop,
    Other,
}

struct Reader {
    file: File,
    open: Vec<(usize, Open)>,
    /// Whether methods after `private` are written, for each class around.
    guarded: Vec<bool>,
}

impl Reader {
    fn at(&self, index: usize) -> &str {
        self.file.at(index)
    }

    /// Whether token `index` is the first on its line.
    fn first(&self, index: usize) -> bool {
        let start = self.file.span(index).start;
        let before = index.checked_sub(1).map_or(0, |at| self.file.span(at).end);
        index == 0 || self.file.text[before..start].contains('\n')
    }

    /// Whether a statement or value begins at token `index`: `if` there is no afterthought.
    fn begins(&self, index: usize) -> bool {
        self.first(index)
            || match self.file.kind(index - 1) {
                Some(TokenKind::Sign) => !matches!(self.at(index - 1), ")" | "]" | "}"),
                Some(TokenKind::Word) => matches!(
                    self.at(index - 1),
                    "and" | "begin" | "do" | "else" | "ensure" | "not" | "or" | "then"
                ),
                // The hole of a string.
                Some(TokenKind::Text) => self.at(index - 1).ends_with("#{"),
                _ => false,
            }
    }

    fn class(&self) -> Option<usize> {
        self.open.iter().rev().find_map(|(_, open)| match open {
            Open::Type(class) => Some(*class),
            _ => None,
        })
    }

    /// The name `A::B` from token `from`, and the token after it.
    fn whole(&self, from: usize) -> Option<(String, usize)> {
        let mut name = String::new();
        let mut at = from;
        if self.at(at) == "::" {
            at += 1;
        }
        loop {
            if !self.file.is_word(at) || !self.at(at).starts_with(char::is_uppercase) {
                return None;
            }
            name.push_str(self.at(at));
            at += 1;
            if self.at(at) != "::" {
                return Some((name, at));
            }
            name.push_str("::");
            at += 1;
        }
    }

    fn declare(&mut self, mut decl: Decl, start: usize) -> usize {
        decl.parent = decl.parent.or_else(|| self.class());
        decl.doc = self.file.doc_before(self.file.span(start).start);
        self.file.decls.push(decl);
        self.file.decls.len() - 1
    }

    fn type_at(&mut self, start: usize) {
        let kind = if self.at(start) == "class" {
            Kind::Class
        } else {
            Kind::Trait
        };
        if self.at(start + 1) == "<<" {
            self.open.push((start, Open::Own));
            self.guarded.push(false);
            return;
        }
        let Some((name, after)) = self.whole(start + 1) else {
            self.open.push((start, Open::Other));
            return;
        };
        let parent = self.class();
        let full = match parent {
            Some(parent) => format!("{}::{name}", self.file.decls[parent].full),
            None => name,
        };
        let from = self.file.span(start).start;
        let named = self.file.span(after - 1);
        let mut decl = Decl::new(kind, named, Span::new(from, named.end));
        decl.full = full;
        let mut end = named.end;
        if self.at(after) == "<"
            && let Some((base, after)) = self.whole(after + 1)
        {
            decl.bases.push(base);
            end = self.file.span(after - 1).end;
        }
        decl.body = Some(Span::new(end, end));
        let index = self.declare(decl, start);
        self.open.push((start, Open::Type(index)));
        self.guarded.push(false);
    }

    /// The parameters from token `from` to before `end`; each is known in the method.
    fn params(&mut self, from: usize, end: usize) -> Vec<Param> {
        let mut params = Vec::new();
        let mut at = from;
        let mut fresh = true;
        while at < end {
            match self.at(at) {
                "," => fresh = true,
                "(" | "[" | "{" => {
                    at = self.file.after(at);
                    fresh = false;
                    continue;
                }
                "*" | "**" | "&" | ";" => {}
                _ if fresh && self.file.is_word(at) => {
                    let sign = match self.at(at.wrapping_sub(1)) {
                        sign @ ("*" | "**" | "&") => sign,
                        _ => "",
                    };
                    let key = if self.at(at + 1) == ":" { ":" } else { "" };
                    let name = format!("{sign}{}{key}", self.at(at));
                    params.push(Param { name, ty: None });
                    let name = self.file.span(at);
                    // Its scope is set where the method ends.
                    self.local(name, None, None);
                    fresh = false;
                }
                _ => fresh = false,
            }
            at += 1;
        }
        params
    }

    fn local(&mut self, name: Span, ty: Option<String>, value: Option<usize>) {
        self.file.locals.push(Local {
            name,
            scope: Span::new(name.start, self.file.text.len()),
            ty,
            value,
            element: false,
        });
    }

    /// The token after the statement's line that token `from` is on.
    fn line_end(&self, from: usize) -> usize {
        let mut at = from;
        while at < self.file.tokens.len() {
            let joins = |at: usize| {
                let word = self.at(at);
                self.file.kind(at) == Some(TokenKind::Sign)
                    && !matches!(word, ")" | "]" | "}" | "|" | ";")
            };
            if at > from && self.first(at) && !matches!(self.at(at), "." | "&.") && !joins(at - 1) {
                break;
            }
            if self.at(at) == ";" {
                break;
            }
            at = self.file.after(at);
        }
        at.min(self.file.tokens.len())
    }

    /// The last token of the value that begins at token `from`, when it only names, calls and
    /// makes things.
    fn value(&self, from: usize) -> Option<usize> {
        let end = self.line_end(from);
        let mut at = from;
        let mut last = None;
        if self.file.kind(from) == Some(TokenKind::Text) {
            return Some(from);
        }
        while at < end {
            let word = self.at(at);
            match self.file.kind(at)? {
                TokenKind::Sign if matches!(word, "." | "&." | "::") => {}
                TokenKind::Sign if matches!(word, "(" | "[" | "{") => {
                    at = self.file.after(at);
                    last = Some(at - 1);
                    continue;
                }
                TokenKind::Sign => return None,
                _ if matches!(word, "do" | "if" | "unless") => break,
                _ if RUBY.keywords.contains(&word) => return None,
                // `find 3`: what it gives does not depend on that.
                _ if last == Some(at - 1) => break,
                _ => last = Some(at),
            }
            at += 1;
        }
        last
    }

    fn method(&mut self, start: usize) {
        let mut at = start + 1;
        let mut own = self.open.iter().any(|(_, open)| *open == Open::Own);
        if self.at(at + 1) == "." && self.file.span(at + 1).start == self.file.span(at).end {
            own = true;
            at += 2;
        }
        let mut name = self.file.span(at);
        let in_class = self.class().is_some();
        // `name=`, which is set, and signs such as `==`.
        let next = self.file.span(at + 1);
        let sets = self.at(at + 1) == "=" && next.start == name.end && !self.first(at + 2);
        if sets {
            name.end = next.end;
            at += 1;
        }
        let made = name.of(&self.file.text) == "initialize";
        let kind = match (in_class, made) {
            (true, true) => Kind::Constructor,
            (true, false) => Kind::Method,
            _ => Kind::Function,
        };
        let from = self.file.span(start).start;
        let mut decl = Decl::new(kind, name, Span::new(from, name.end));
        decl.is_static = Some(own);
        decl.guarded =
            self.guarded.last() == Some(&true) || self.at(start.wrapping_sub(1)) == "private";
        decl.full = name.of(&self.file.text).to_string();
        let mut after = at + 1;
        let mut head = name.end;
        let mut inner = None;
        if self.at(after) == "(" {
            let end = self.file.after(after);
            inner = Some((after + 1, end - 1));
            head = self.file.span(end - 1).end;
            after = end;
        } else if !self.first(after) && !matches!(self.at(after), ";" | "=") {
            let end = self.line_end(after);
            inner = Some((after, end));
            head = self.file.span(end - 1).end;
            after = end;
        }
        decl.body = Some(Span::new(head, head));
        let index = self.declare(decl, start);
        let first = self.file.locals.len();
        if let Some((from, to)) = inner {
            let params = self.params(from, to);
            self.file.decls[index].params = params;
        }
        let doc = self.file.decls[index].doc.clone();
        self.file.decls[index].ty = tagged(&doc, "@return");
        for at in first..self.file.locals.len() {
            let name = self.file.locals[at].name.of(&self.file.text);
            let ty = tagged(&doc, &format!("@param {name} "));
            self.file.locals[at].ty = ty;
        }
        // `def total = price * 2` has no `end`.
        if self.at(after) == "=" && !self.first(after) {
            let end = self.line_end(after + 1);
            self.close(index, self.file.span(end.saturating_sub(1)).end);
        } else {
            self.open.push((start, Open::Method(index)));
        }
    }

    /// The declaration `index` ends at `end`.
    fn close(&mut self, index: usize, end: usize) {
        let decl = &mut self.file.decls[index];
        decl.span.end = end;
        if let Some(body) = &mut decl.body {
            body.end = end;
        }
    }

    /// `attr_reader :total`.
    fn attributes(&mut self, start: usize) {
        let end = self.line_end(start + 1);
        let doc = self.file.doc_before(self.file.span(start).start);
        for at in start + 1..end {
            if self.file.kind(at) == Some(TokenKind::Text) && self.at(at).starts_with(':') {
                self.property(at, tagged(&doc, "@return"), start);
            }
        }
    }

    fn property(&mut self, at: usize, ty: Option<String>, start: usize) -> usize {
        let whole = self.file.span(at);
        let name = Span::new(whole.start + 1, whole.end);
        let mut decl = Decl::new(Kind::Property, name, whole);
        decl.full = name.of(&self.file.text).to_string();
        decl.ty = ty;
        self.declare(decl, start)
    }

    /// `NAME = value` and `Point = Struct.new(:x, :y)`.
    fn constant(&mut self, at: usize) {
        let name = self.file.span(at);
        let end = self.line_end(at + 2);
        let last = self.file.span(end - 1).end;
        let made = matches!(self.at(at + 2), "Struct" | "Data") && self.at(at + 3) == ".";
        let kind = if made { Kind::Struct } else { Kind::Constant };
        let mut decl = Decl::new(kind, name, Span::new(name.start, last));
        let own = name.of(&self.file.text).to_string();
        let parent = self.class();
        decl.full = match parent {
            Some(parent) if made => format!("{}::{own}", self.file.decls[parent].full),
            _ => own,
        };
        decl.is_static = Some(true);
        let index = self.declare(decl, at);
        if made {
            for at in at + 5..end {
                if self.file.kind(at) == Some(TokenKind::Text) && self.at(at).starts_with(':') {
                    let made = self.property(at, None, at);
                    self.file.decls[made].parent = Some(index);
                }
            }
        }
    }

    fn word(&mut self, at: usize) {
        let word = self.at(at).to_string();
        let before = at
            .checked_sub(1)
            .map_or("", |at| self.file.at(at))
            .to_string();
        let next = self.at(at + 1).to_string();
        let member = matches!(before.as_str(), "." | "&." | "::");
        let tight = self.file.span(at + 1).start == self.file.span(at).end;
        let key = next == ":" && tight;
        if member || key || before == "def" || before == "alias" {
            return;
        }
        match word.as_str() {
            "class" | "module" => self.type_at(at),
            "def" => self.method(at),
            "begin" | "case" => self.open.push((at, Open::Other)),
            "if" | "unless" if self.begins(at) => self.open.push((at, Open::Other)),
            "while" | "until" if self.begins(at) => self.open.push((at, Open::Loop)),
            "for" => {
                let mut name = at + 1;
                while self.file.is_word(name) && self.at(name) != "in" {
                    self.local(self.file.span(name), None, None);
                    name += 1 + usize::from(self.at(name + 1) == ",");
                }
                self.open.push((at, Open::Loop));
            }
            "do" => {
                let line = |from: usize| (from..at).skip(1).all(|at| !self.first(at));
                let of_loop = self
                    .open
                    .last()
                    .is_some_and(|(from, open)| *open == Open::Loop && line(*from));
                if !of_loop {
                    self.open.push((at, Open::Other));
                }
            }
            "end" => self.end(at),
            "private" | "protected" if self.first(at) && self.first(at + 1) => {
                if let Some(guarded) = self.guarded.last_mut() {
                    *guarded = true;
                }
            }
            "public" if self.first(at) && self.first(at + 1) => {
                if let Some(guarded) = self.guarded.last_mut() {
                    *guarded = false;
                }
            }
            "attr_reader" | "attr_writer" | "attr_accessor" if self.class().is_some() => {
                self.attributes(at);
            }
            "include" | "prepend" if self.first(at) => {
                if let (Some(class), Some((name, _))) = (self.class(), self.whole(at + 1)) {
                    self.file.decls[class].bases.push(name);
                }
            }
            _ if RUBY.keywords.contains(&word.as_str()) => {}
            _ if word.starts_with(char::is_uppercase) => {
                if next == "=" && self.first(at) {
                    self.constant(at);
                }
            }
            _ => self.assigned(at, &next),
        }
    }

    /// A variable that gets its value at token `at`.
    fn assigned(&mut self, at: usize, next: &str) {
        let name = self.file.span(at);
        let before = at.checked_sub(1).map_or("", |at| self.file.at(at));
        if before == "=>" {
            // `rescue Failed => error`.
            let rescued = (1..at).rev().take_while(|at| !self.first(*at + 1));
            let rescued = rescued.into_iter().any(|at| self.at(at) == "rescue");
            if rescued || self.at(at.saturating_sub(3)) == "rescue" {
                let class = Some(self.at(at - 2).to_string());
                self.local(name, class, None);
            }
        } else if matches!(next, "=" | "||=") {
            let value = self.value(at + 2);
            self.local(name, None, value);
        } else if next == "," && self.first(at) {
            // `a, b = pair`.
            let end = self.line_end(at);
            let names: Vec<usize> = (at..end).take_while(|at| self.at(*at) != "=").collect();
            if names.len() < end - at
                && names
                    .iter()
                    .all(|at| self.file.is_word(*at) || self.at(*at) == ",")
            {
                for name in names {
                    if self.file.is_word(name) {
                        self.local(self.file.span(name), None, None);
                    }
                }
            }
        }
    }

    /// `|a, (b, c)|` after `{` or `do`.
    fn block(&mut self, at: usize) {
        let mut name = at + 1;
        while name < self.file.tokens.len() && self.at(name) != "|" && !self.first(name) {
            if self.file.is_word(name) && self.at(name - 1) != "=" {
                self.local(self.file.span(name), None, None);
            }
            name += 1;
        }
    }

    fn end(&mut self, at: usize) {
        let Some((start, open)) = self.open.pop() else {
            return;
        };
        self.file.pairs[start] = Some(at);
        self.file.pairs[at] = Some(start);
        let end = self.file.span(at).end;
        match open {
            Open::Type(index) => {
                self.guarded.pop();
                self.close(index, end);
            }
            Open::Own => {
                self.guarded.pop();
            }
            Open::Method(index) => self.close(index, end),
            Open::Loop | Open::Other => {}
        }
    }

    fn read(mut self) -> File {
        for at in 0..self.file.tokens.len() {
            match self.file.kind(at) {
                Some(TokenKind::Word) => self.word(at),
                Some(TokenKind::Variable) if matches!(self.at(at + 1), "=" | "||=") => {
                    let value = self.value(at + 2);
                    self.local(self.file.span(at), None, value);
                }
                Some(TokenKind::Variable) => self.local(self.file.span(at), None, None),
                Some(TokenKind::Sign)
                    if self.at(at) == "|" && at > 0 && matches!(self.at(at - 1), "{" | "do") =>
                {
                    self.block(at);
                }
                _ => {}
            }
        }
        // What is still being written goes on to the end.
        let end = self.file.text.len();
        while let Some((_, open)) = self.open.pop() {
            if let Open::Type(index) | Open::Method(index) = open {
                self.close(index, end);
            }
        }
        self.scopes();
        self.file
    }

    /// Variables are known in their method, those of objects in their class.
    fn scopes(&mut self) {
        let file = &self.file;
        let around = |at: usize, called: bool| {
            file.around(at, |decl| {
                if called {
                    decl.kind.is_called()
                } else {
                    decl.kind.is_type()
                }
            })
            .map(|index| file.decls[index].span)
        };
        let whole = Span::new(0, file.text.len());
        let scopes: Vec<Span> = file
            .locals
            .iter()
            .map(|local| {
                let at = local.name.start;
                match file.text[at..].chars().next() {
                    Some('$') => whole,
                    Some('@') => around(at, false).unwrap_or(whole),
                    _ => around(at, true)
                        .or_else(|| around(at, false))
                        .unwrap_or(whole),
                }
            })
            .collect();
        for (local, scope) in self.file.locals.iter_mut().zip(scopes) {
            local.scope = scope;
        }
    }
}

pub fn read(path: &Path, text: &str) -> File {
    let file = File::new(path, text, lex(text), &RUBY);
    let reader = Reader {
        file,
        open: Vec::new(),
        guarded: Vec::new(),
    };
    reader.read()
}

/// The class of the expression whose last token is `last`.
pub fn type_of(world: &World, file: &Arc<File>, last: usize, depth: usize) -> Option<Meant> {
    if depth > DEPTH {
        return None;
    }
    let start = file.span(last).start;
    let class = |name: &str, named: bool| {
        let class = world.resolve(file, start, name, true)?.clone();
        Some(Meant { class, named })
    };
    let word = file.at(last);
    let names = Names { world, type_of };
    match file.kind(last)? {
        TokenKind::Text if word.starts_with(':') => class("Symbol", false),
        TokenKind::Text if word.starts_with('/') => class("Regexp", false),
        TokenKind::Text if word.starts_with(['%', '[']) && word[1..].starts_with(['w', 'i']) => {
            class("Array", false)
        }
        TokenKind::Text => class("String", false),
        TokenKind::Number if word.contains('.') => class("Float", false),
        TokenKind::Number => class("Integer", false),
        TokenKind::Variable => dynamic::local(&names, file, word, start, depth),
        TokenKind::Sign => {
            let open = file.pairs[last].filter(|pair| *pair < last)?;
            let before = open.checked_sub(1);
            let tight = before.is_some_and(|at| file.span(at).end == file.span(open).start);
            let named = before.is_some_and(|at| {
                let kind = file.kind(at);
                kind == Some(TokenKind::Word) && !RUBY.keywords.contains(&file.at(at))
                    || kind == Some(TokenKind::Variable)
                    || matches!(file.at(at), ")" | "]")
            });
            match word {
                ")" if named && tight => type_of(world, file, before?, depth + 1),
                ")" => type_of(world, file, last.checked_sub(1)?, depth + 1),
                "]" if !(named && tight) => class("Array", false),
                "}" if !named => class("Hash", false),
                _ => None,
            }
        }
        TokenKind::Word if word == "self" => {
            let index = file.around(start, |decl| decl.kind.is_type())?;
            let method = file.around(start, |decl| decl.kind.is_called());
            // In a class but in no method of it, `self` is the class.
            let method = method.map(|at| &file.decls[at]);
            let method = method.filter(|m| m.span.start > file.decls[index].span.start);
            let class = Found {
                file: Arc::clone(file),
                index,
            };
            let named = method.is_none_or(|method| method.is_static == Some(true));
            Some(Meant { class, named })
        }
        TokenKind::Word => {
            if word.starts_with(char::is_uppercase) {
                let mut from = last;
                while from >= 2 && file.at(from - 1) == "::" && file.is_word(from - 2) {
                    from -= 2;
                }
                let whole: String = (from..=last).map(|at| file.at(at)).collect();
                if let Some(found) = class(&whole, true) {
                    return Some(found);
                }
            }
            if let Some(before) = world.receiver(file, last) {
                let on = type_of(world, file, before, depth + 1)?;
                if on.named && word == "new" {
                    return Some(Meant { named: false, ..on });
                }
                return given(world, &world.member(&on.class, word, true)?, depth);
            }
            if file.at(last + 1) != "("
                && let Some(ty) = dynamic::local(&names, file, word, start, depth)
            {
                return Some(ty);
            }
            given(world, &names.bare(file, last)?, depth)
        }
    }
}

/// What `member` gives, as its comment says, or the class its variable has.
fn given(world: &World, member: &Found, depth: usize) -> Option<Meant> {
    let decl = member.decl();
    let at = decl.name.start;
    if let Some(ty) = &decl.ty {
        let class = world.resolve(&member.file, at, ty, true)?.clone();
        return Some(Meant {
            class,
            named: false,
        });
    }
    if decl.kind != Kind::Property {
        return None;
    }
    // `attr_reader :order` with `@order = Order.new`.
    let names = Names { world, type_of };
    dynamic::local(
        &names,
        &member.file,
        &format!("@{}", member.name()),
        at,
        depth + 1,
    )
}

/// The line of the first thing a file does when it is run, but declaring and requiring.
pub fn starts(file: &File) -> Option<usize> {
    let mut at = 0;
    while at < file.tokens.len() {
        let word = file.at(at);
        match word {
            "class" | "module" | "def" => at = file.after(at),
            ";" => at += 1,
            _ => {
                let start = file.span(at).start;
                let line = file.text[..start].matches('\n').count();
                let end = file.text[start..]
                    .find('\n')
                    .map_or(file.text.len(), |e| start + e);
                let skips = matches!(
                    word,
                    "require" | "require_relative" | "include" | "using" | "load"
                );
                if !skips {
                    return Some(line);
                }
                at = file.tokens.partition_point(|token| token.span.start < end);
            }
        }
    }
    None
}

#[cfg(test)]
#[path = "read_test.rs"]
mod tests;
