//! What a Lua file declares, read from its tokens; it may be half written.
//!
//! A table that has functions, or is made at the top of a file, is taken for a class: its
//! functions and fields are its members. A local one is only known in its file, unless the file
//! returns it: `require` then gives it.

use std::path::Path;
use std::sync::Arc;

use devforge_classes::dynamic::{self, DEPTH, Meant, Names};
use devforge_classes::{Decl, Dialect, File, Found, Kind, Local, Param, Span, TokenKind, World};

use crate::lex::lex;

pub static LUA: Dialect = Dialect {
    name: "lua",
    separator: ".",
    keywords: &[
        "and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in",
        "local", "not", "or", "repeat", "return", "then", "until", "while",
    ],
    scalars: &[],
    aliases: &[],
    constants: &["false", "nil", "true"],
    this: "self",
    on_object: &[".", ":"],
    on_type: &[],
    own: &[],
    base: "",
    bare_members: false,
    bare_calls: false,
    import: |full| full.to_string(),
    plain,
};

/// The mark of the table a file returns.
const MODULE: &str = "module";

/// A comment without its signs.
fn plain(comment: &str) -> String {
    let lines = comment.lines().map(|line| {
        let line = line.trim().trim_start_matches('-');
        let line = line.trim_start_matches("[[").trim_end_matches("]]");
        line.strip_prefix(' ').unwrap_or(line).trim_end()
    });
    lines.collect::<Vec<_>>().join("\n").trim().to_string()
}

/// The type after `tag` of a comment, as LuaCATS has it: `---@return Order?`.
fn tagged(doc: &str, tag: &str) -> Option<String> {
    let line = doc.lines().find_map(|line| line.trim().strip_prefix(tag))?;
    let line = line.trim_start();
    let end = line.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.')));
    let ty = &line[..end.unwrap_or(line.len())];
    (!ty.is_empty()).then(|| ty.to_string())
}

struct Reader {
    file: File,
    /// The first and last token of each block, the outer one first.
    blocks: Vec<(usize, usize)>,
    /// What tells the local tables of this file from those of others: `shop/order.lua`.
    place: String,
}

/// `path` from the folder it is in.
fn place(path: &Path) -> String {
    let parts: Vec<_> = path.iter().map(|part| part.to_string_lossy()).collect();
    parts[parts.len().saturating_sub(2)..].join("/")
}

impl Reader {
    fn at(&self, index: usize) -> &str {
        self.file.at(index)
    }

    /// Pairs what `end` and `until` close with those.
    fn pair(&mut self) {
        let mut open: Vec<usize> = Vec::new();
        // `for` and `while` whose `do` was not there yet.
        let mut waits = false;
        for at in 0..self.file.tokens.len() {
            // A field may be called like no keyword, so each is one.
            if !self.file.is_word(at) {
                continue;
            }
            match self.at(at) {
                "function" | "if" | "repeat" => open.push(at),
                "for" | "while" => {
                    open.push(at);
                    waits = true;
                }
                "do" if waits => waits = false,
                "do" => open.push(at),
                "end" | "until" => {
                    if let Some(start) = open.pop() {
                        self.file.pairs[start] = Some(at);
                        self.file.pairs[at] = Some(start);
                        self.blocks.push((start, at));
                    }
                }
                _ => {}
            }
        }
        let last = self.file.tokens.len();
        self.blocks
            .extend(open.into_iter().map(|start| (start, last)));
        self.blocks.sort_unstable();
    }

    /// The innermost block around token `at`.
    fn block(&self, at: usize) -> Option<(usize, usize)> {
        let around = |(start, end): &&(usize, usize)| *start < at && at <= *end;
        self.blocks.iter().rev().find(around).copied()
    }

    /// Where a block that ends with token `end` ends in the text.
    fn end_of(&self, block: Option<(usize, usize)>) -> usize {
        match block {
            Some((_, end)) if end < self.file.tokens.len() => self.file.span(end).end,
            _ => self.file.text.len(),
        }
    }

    fn local(
        &mut self,
        at: usize,
        block: Option<(usize, usize)>,
        ty: Option<String>,
        value: Option<usize>,
    ) {
        let name = self.file.span(at);
        let scope = Span::new(name.start, self.end_of(block));
        self.file.locals.push(Local {
            name,
            scope,
            ty,
            value,
            element: false,
        });
    }

    fn line_start(&self, at: usize) -> usize {
        self.file.span(at).start
    }

    /// Whether a statement begins at token `at`, as far as the one before tells.
    fn begins(&self, at: usize) -> bool {
        let Some(before) = at.checked_sub(1) else {
            return true;
        };
        let word = self.at(before);
        match self.file.kind(before) {
            Some(TokenKind::Sign) => matches!(word, ")" | "]" | "}" | ";" | "::" | "..."),
            Some(TokenKind::Word) => {
                !LUA.keywords.contains(&word)
                    || matches!(word, "do" | "else" | "end" | "repeat" | "then" | "break")
            }
            _ => true,
        }
    }

    /// The last token of the value that begins at token `from`, when it only names, calls and
    /// indexes.
    fn value(&self, from: usize) -> Option<usize> {
        let mut at = from;
        if self.file.kind(from) == Some(TokenKind::Text) || self.at(from) == "{" {
            return Some(self.file.after(from) - 1);
        }
        loop {
            if !self.file.is_word(at) || LUA.keywords.contains(&self.at(at)) {
                return None;
            }
            at += 1;
            loop {
                match self.at(at) {
                    "(" | "[" | "{" => at = self.file.after(at),
                    _ if self.file.kind(at) == Some(TokenKind::Text) => at += 1,
                    _ => break,
                }
            }
            match self.at(at) {
                "." | ":" => at += 1,
                _ if self.file.kind(at) == Some(TokenKind::Sign)
                    && !matches!(self.at(at), ")" | "}" | ";" | "," | "::") =>
                {
                    return None;
                }
                "and" | "or" => return None,
                _ => return Some(at - 1),
            }
        }
    }

    /// The class the table `name` is at token `at`; made when there is none yet.
    fn table(&mut self, at: usize, name: &str) -> usize {
        let known = self.file.decls.iter().position(|decl| {
            decl.parent.is_none() && decl.kind == Kind::Class && self.file.name(decl) == name
        });
        if let Some(known) = known {
            return known;
        }
        let offset = self.line_start(at);
        let local = dynamic::locals(&self.file, name, offset);
        let local = local.first().map(|local| local.name);
        let span = local.unwrap_or(self.file.span(at));
        let mut decl = Decl::new(Kind::Class, span, span);
        decl.is_static = None;
        decl.hidden = local.is_some();
        decl.full = if decl.hidden {
            format!("{}:{name}", self.place)
        } else {
            name.to_string()
        };
        decl.doc = self.file.doc_before(self.statement(span.start));
        self.file.decls.push(decl);
        self.file.decls.len() - 1
    }

    /// Where the line that `offset` is on begins, without its indentation.
    fn statement(&self, offset: usize) -> usize {
        let line = self.file.text[..offset].rfind('\n').map_or(0, |at| at + 1);
        let text = &self.file.text[line..];
        line + text.len() - text.trim_start().len()
    }

    /// A member of the class `parent`; its class is at least as long.
    fn member(&mut self, parent: usize, mut decl: Decl) -> usize {
        let name = decl.name.of(&self.file.text).to_string();
        let same = |(_, other): &(usize, &Decl)| {
            other.parent == Some(parent) && self.file.name(other) == name
        };
        if let Some((known, _)) = self.file.decls.iter().enumerate().find(same) {
            return known;
        }
        decl.is_static = None;
        decl.parent = Some(parent);
        decl.full = name;
        let end = decl.span.end;
        let class = &mut self.file.decls[parent];
        class.span.end = class.span.end.max(end);
        self.file.decls.push(decl);
        self.file.decls.len() - 1
    }

    /// The parameters of the function at token `start`, which open at token `open`.
    fn params(&mut self, start: usize, open: usize) -> Vec<Param> {
        let end = self.file.after(open);
        let doc = self.file.doc_before(self.statement(self.line_start(start)));
        let block = self.blocks.iter().find(|(from, _)| *from == start).copied();
        let mut params = Vec::new();
        for at in open + 1..end.saturating_sub(1) {
            let name = self.at(at).to_string();
            if name == "..." {
                params.push(Param { name, ty: None });
            } else if self.file.is_word(at) {
                let ty = doc
                    .lines()
                    .find_map(|line| tagged(line, &format!("@param {name} ")));
                self.local(at, block, ty, None);
                params.push(Param { name, ty: None });
            }
        }
        params
    }

    /// The function at token `start`, called what `name` is.
    fn function(&self, start: usize, from: usize, name: Span, head: usize) -> Decl {
        let end = self.end_of(self.blocks.iter().find(|(at, _)| *at == start).copied());
        let mut decl = Decl::new(Kind::Function, name, Span::new(from, end));
        decl.body = Some(Span::new(head, end));
        decl.doc = self.file.doc_before(from);
        decl.ty = tagged(&decl.doc, "@return");
        decl
    }

    /// `function name(…)`, `function Shop.order:total(…)` and `name = function(…)`.
    fn functions(&mut self, start: usize) {
        let local = start
            .checked_sub(1)
            .is_some_and(|at| self.at(at) == "local");
        let mut open = start + 1;
        while self.file.is_word(open) || matches!(self.at(open), "." | ":") {
            open += 1;
        }
        if self.at(open) != "(" {
            return;
        }
        let head = self.file.span(self.file.after(open) - 1).end;
        if open == start + 1 {
            self.params(start, open);
            return;
        }
        let from = self.line_start(if local { start - 1 } else { start });
        let name = self.file.span(open - 1);
        let mut decl = self.function(start, from, name, head);
        if open == start + 2 {
            if local {
                let around = self.block(start);
                self.local(start + 1, around, None, None);
            }
            decl.hidden = local;
            decl.full = if local {
                format!("{}:{}", self.place, name.of(&self.file.text))
            } else {
                name.of(&self.file.text).to_string()
            };
            decl.is_static = None;
            decl.params = self.params(start, open);
            self.file.decls.push(decl);
            return;
        }
        // `function a.b.c()`: `c` is known of `b` where nothing more is.
        let table = self.at(open - 3).to_string();
        let class = self.table(open - 3, &table);
        decl.kind = Kind::Method;
        decl.params = self.params(start, open);
        self.member(class, decl);
    }

    /// `Shop.name = value` at token `at`, the table's name.
    fn field(&mut self, at: usize) {
        let (name, set) = (at + 2, at + 3);
        let table = self.at(at).to_string();
        let class = if table == "self" {
            let offset = self.line_start(at);
            let method = self.file.around(offset, |decl| decl.kind == Kind::Method);
            match method.and_then(|method| self.file.decls[method].parent) {
                Some(class) => class,
                None => return,
            }
        } else {
            self.table(at, &table)
        };
        let start = self.statement(self.line_start(name));
        self.assigned(class, name, set + 1, start);
    }

    /// The member called what token `name` is, whose value begins at token `from`; `start` is
    /// where all of it begins in the text.
    fn assigned(&mut self, class: usize, name: usize, from: usize, start: usize) {
        let span = self.file.span(name);
        if self.at(from) == "function" && self.at(from + 1) == "(" {
            let head = self.file.span(self.file.after(from + 1) - 1).end;
            let mut decl = self.function(from, start, span, head);
            decl.kind = Kind::Method;
            // Its parameters are read where the function is.
            let end = self.file.after(from + 1) - 1;
            let names = (from + 2..end).filter(|at| self.at(*at) != ",");
            decl.params = names
                .map(|at| Param {
                    name: self.at(at).to_string(),
                    ty: None,
                })
                .collect();
            self.member(class, decl);
            return;
        }
        let end = self.value(from).unwrap_or(from);
        let mut decl = Decl::new(
            Kind::Field,
            span,
            Span::new(span.start, self.file.span(end).end),
        );
        decl.doc = self.file.doc_before(start);
        self.member(class, decl);
    }

    /// The fields written in the table that opens at token `open`.
    fn fields(&mut self, class: usize, open: usize) {
        let end = self.file.after(open);
        let mut at = open + 1;
        while at + 1 < end {
            if self.file.is_word(at)
                && self.at(at + 1) == "="
                && matches!(self.at(at - 1), "{" | "," | ";")
            {
                self.assigned(class, at, at + 2, self.line_start(at));
                at += 2;
            } else {
                // Not into what is inside of a value.
                at = if self.at(at) == "function" || matches!(self.at(at), "(" | "{" | "[") {
                    self.file.after(at)
                } else {
                    at + 1
                };
            }
        }
    }

    /// The name at token `at` gets the value from token `from`.
    fn made(&mut self, at: usize, from: usize) {
        let top = self.block(at).is_none();
        // `setmetatable({…}, {__index = Animal})`, too.
        let wrapped = self.at(from) == "setmetatable" && self.at(from + 1) == "(";
        let open = if wrapped { from + 2 } else { from };
        if !top || self.at(open) != "{" {
            return;
        }
        let name = self.at(at).to_string();
        let class = self.table(at, &name);
        let end = self.file.after(open);
        let whole = self.file.span(end - 1).end;
        let decl = &mut self.file.decls[class];
        decl.span.end = decl.span.end.max(whole);
        self.fields(class, open);
        if wrapped {
            self.inherits(class, end, self.file.after(from + 1));
        }
    }

    /// What the class takes from the table after `__index =` between two tokens.
    fn inherits(&mut self, class: usize, from: usize, to: usize) {
        for at in from..to {
            if self.at(at) == "__index" && self.at(at + 1) == "=" && self.file.is_word(at + 2) {
                let base = self.at(at + 2).to_string();
                self.base(class, &base);
            }
        }
    }

    fn base(&mut self, class: usize, base: &str) {
        let known = |decl: &&Decl| {
            decl.parent.is_none() && decl.kind == Kind::Class && self.file.name(decl) == base
        };
        let full = self
            .file
            .decls
            .iter()
            .find(known)
            .map(|decl| decl.full.clone());
        let full = full.unwrap_or_else(|| base.to_string());
        let own = &mut self.file.decls[class];
        if own.full != full {
            own.bases.push(full);
        }
    }

    fn word(&mut self, at: usize) {
        let word = self.at(at).to_string();
        match word.as_str() {
            "function" => return self.functions(at),
            "for" => {
                let block = self.blocks.iter().find(|(from, _)| *from == at).copied();
                let mut name = at + 1;
                while self.file.is_word(name) && !LUA.keywords.contains(&self.at(name)) {
                    self.local(name, block, None, None);
                    name += 1 + usize::from(self.at(name + 1) == ",");
                }
                return;
            }
            "local" if self.at(at + 1) != "function" => {
                let mut names = Vec::new();
                let mut next = at + 1;
                while self.file.is_word(next) && !LUA.keywords.contains(&self.at(next)) {
                    names.push(next);
                    next += 1;
                    // `local file <close>`.
                    if self.at(next) == "<" {
                        next += 3;
                    }
                    if self.at(next) != "," {
                        break;
                    }
                    next += 1;
                }
                let given = self.at(next) == "=";
                let doc = self.file.doc_before(self.line_start(at));
                let around = self.block(at);
                for (index, name) in names.iter().enumerate() {
                    let value = self.value(next + 1).filter(|_| given && index == 0);
                    self.local(*name, around, tagged(&doc, "@type"), value);
                }
                if let ([name], true) = (names.as_slice(), given) {
                    self.made(*name, next + 1);
                }
                return;
            }
            "return" if self.block(at).is_none() => return self.returned(at + 1),
            "setmetatable" if self.at(at + 1) == "(" && self.begins(at) => {
                // `setmetatable(Dog, {__index = Animal})`.
                let name = self.at(at + 2).to_string();
                if self.file.is_word(at + 2) && self.at(at + 3) == "," {
                    let class = self.table(at + 2, &name);
                    self.inherits(class, at + 4, self.file.after(at + 1));
                }
                return;
            }
            _ if LUA.keywords.contains(&word.as_str()) => return,
            _ => {}
        }
        if !self.begins(at) {
            return;
        }
        if self.at(at + 1) == "." && self.file.is_word(at + 2) && self.at(at + 3) == "=" {
            self.field(at);
        } else if self.at(at + 1) == "=" {
            let known = !dynamic::locals(&self.file, &word, self.line_start(at)).is_empty();
            let value = self.value(at + 2);
            if self.at(at + 2) == "function" && !known {
                let from = self.line_start(at);
                let span = self.file.span(at);
                let head = self.file.span(self.file.after(at + 3) - 1).end;
                let mut decl = self.function(at + 2, from, span, head);
                decl.full = word;
                decl.is_static = None;
                self.file.decls.push(decl);
                return;
            }
            if !known {
                self.made(at, at + 2);
            }
            let known_table = self
                .file
                .decls
                .iter()
                .any(|decl| decl.name == self.file.span(at));
            if !known_table {
                // What it is from here on; a new one is known everywhere.
                let around = if known { self.block(at) } else { None };
                self.local(at, around, None, value);
            }
        }
    }

    /// What the file gives to `require`.
    fn returned(&mut self, at: usize) {
        let name = self.at(at).to_string();
        let class = if name == "{" {
            let span = self.file.span(at - 1);
            let end = self.file.span(self.file.after(at) - 1).end;
            let mut decl = Decl::new(Kind::Class, span, Span::new(span.start, end));
            decl.is_static = None;
            decl.hidden = true;
            decl.full = format!("{}:return", self.place);
            self.file.decls.push(decl);
            let class = self.file.decls.len() - 1;
            self.fields(class, at);
            class
        } else {
            // `return setmetatable(M, {…})`.
            let name = if name == "setmetatable" {
                self.at(at + 2).to_string()
            } else {
                name
            };
            let known = self.file.decls.iter().position(|decl| {
                decl.parent.is_none() && decl.kind == Kind::Class && self.file.name(decl) == name
            });
            match known {
                Some(known) => known,
                None => return,
            }
        };
        self.file.decls[class].attributes.push(MODULE.into());
    }

    fn read(mut self) -> File {
        self.pair();
        for at in 0..self.file.tokens.len() {
            let member = at > 0 && matches!(self.at(at - 1), "." | ":");
            if self.file.is_word(at) && !member {
                self.word(at);
            }
        }
        self.sort();
        self.file
    }

    /// Members come after what they are in, as the outline takes them.
    fn sort(&mut self) {
        let decls = std::mem::take(&mut self.file.decls);
        let key = |index: usize| {
            let decl = &decls[index];
            let first = decl
                .parent
                .map_or(decl.span.start, |parent| decls[parent].span.start);
            (
                first,
                decl.parent.unwrap_or(index),
                decl.parent.is_some(),
                decl.span.start,
            )
        };
        let mut order: Vec<usize> = (0..decls.len()).collect();
        order.sort_by_key(|index| key(*index));
        let mut places = vec![0; decls.len()];
        for (place, index) in order.iter().enumerate() {
            places[*index] = place;
        }
        self.file.decls = order
            .iter()
            .map(|index| {
                let mut decl = decls[*index].clone();
                decl.parent = decl.parent.map(|parent| places[parent]);
                decl
            })
            .collect();
    }
}

pub fn read(path: &Path, text: &str) -> File {
    let reader = Reader {
        file: File::new(path, text, lex(text), &LUA),
        blocks: Vec::new(),
        place: place(path),
    };
    reader.read()
}

/// The table the file gives that `require(name)` finds: `shop.order` is `shop/order.lua` or
/// `shop/order/init.lua`.
fn required(world: &World, name: &str) -> Option<Meant> {
    let name = name.trim_matches(['"', '\'', '[', ']']).replace('/', ".");
    let parts: Vec<&str> = name.split('.').filter(|part| !part.is_empty()).collect();
    let (last, folders) = parts.split_last()?;
    let mut file: std::path::PathBuf = folders.iter().collect();
    file.push(format!("{last}.lua"));
    let folder: std::path::PathBuf = parts.iter().copied().chain(["init.lua"]).collect();
    let fits = |found: &&Arc<File>| found.path.ends_with(&file) || found.path.ends_with(&folder);
    let mut found: Vec<&Arc<File>> = world.files.iter().filter(fits).collect();
    found.sort_by_key(|file| file.path.as_os_str().len());
    let file = Arc::clone(found.first()?);
    let index = file
        .decls
        .iter()
        .position(|decl| decl.attributes.iter().any(|a| a == MODULE))?;
    Some(Meant {
        class: Found { file, index },
        named: true,
    })
}

/// The table of the expression whose last token is `last`.
pub fn type_of(world: &World, file: &Arc<File>, last: usize, depth: usize) -> Option<Meant> {
    if depth > DEPTH {
        return None;
    }
    let start = file.span(last).start;
    let word = file.at(last);
    let global = |name: &str| {
        let class = world.resolve(file, start, name, true)?.clone();
        Some(Meant { class, named: true })
    };
    let own = |index: usize| Meant {
        class: Found {
            file: Arc::clone(file),
            index,
        },
        named: true,
    };
    // The one the name `at` stands for here, by its declaration.
    let table = |name: &str| {
        let named = |decl: &Decl| {
            decl.parent.is_none() && decl.kind == Kind::Class && file.name(decl) == name
        };
        file.decls.iter().position(named).map(own)
    };
    match file.kind(last)? {
        TokenKind::Text => {
            // `require "order"`.
            let before = last.checked_sub(1).map_or("", |at| file.at(at));
            if before == "require" {
                required(world, word)
            } else {
                global("string")
            }
        }
        TokenKind::Number | TokenKind::Variable => None,
        TokenKind::Sign => {
            let open = file.pairs[last].filter(|pair| *pair < last)?;
            let name = open.checked_sub(1);
            if word != ")" {
                return None;
            }
            let Some(name) =
                name.filter(|at| file.is_word(*at) && !LUA.keywords.contains(&file.at(*at)))
            else {
                return type_of(world, file, last.checked_sub(1)?, depth + 1);
            };
            match file.at(name) {
                "require" => required(world, file.at(open + 1)),
                // Its second argument, or what that takes from.
                "setmetatable" => {
                    let mut at = open + 1;
                    while at < last && file.at(at) != "," {
                        at = file.after(at);
                    }
                    let from = (at..last)
                        .find(|at| file.at(*at) == "__index")
                        .map(|at| at + 2);
                    type_of(world, file, from.unwrap_or(last - 1), depth + 1)
                }
                _ => called(world, file, name, depth),
            }
        }
        TokenKind::Word => {
            if let Some(before) = world.receiver(file, last) {
                let on = type_of(world, file, before, depth + 1)?;
                let member = world.member(&on.class, word, false)?;
                // `Shop.Order`, a table by that name in the project.
                return (member.decl().kind == Kind::Field).then(|| global(word))?;
            }
            let names = Names { world, type_of };
            if word == "self" && dynamic::locals(file, word, start).is_empty() {
                let method = file.around(start, |decl| decl.kind == Kind::Method)?;
                return file.decls[method].parent.map(own);
            }
            dynamic::local(&names, file, word, start, depth)
                .or_else(|| table(word))
                .or_else(|| global(word))
        }
    }
}

/// What the function named at token `name` gives: what its comment says; one that makes things
/// gives one of its table.
fn called(world: &World, file: &Arc<File>, name: usize, depth: usize) -> Option<Meant> {
    let word = file.at(name);
    let on = match world.receiver(file, name) {
        Some(before) => Some(type_of(world, file, before, depth + 1)?),
        None => None,
    };
    let found = match &on {
        Some(on) => world.member(&on.class, word, true)?,
        None => Names { world, type_of }.bare(file, name)?,
    };
    if let Some(ty) = &found.decl().ty {
        let named = |decl: &Decl| decl.kind == Kind::Class && found.file.name(decl) == ty;
        let index = found.file.decls.iter().position(named);
        let class = match index {
            Some(index) => Found {
                file: Arc::clone(&found.file),
                index,
            },
            None => world.resolve(&found.file, 0, ty, true)?.clone(),
        };
        return Some(Meant { class, named: true });
    }
    on.filter(|_| matches!(word, "new" | "create" | "extend"))
}

/// The line of the first thing a file does when it is run, but declaring and requiring. A file
/// that returns something is there to be required.
pub fn starts(file: &File) -> Option<usize> {
    let mut at = 0;
    let mut first = None;
    while at < file.tokens.len() {
        let next = if file.at(at) == "local" { at + 1 } else { at };
        match file.at(next) {
            "function" => at = file.after(next),
            "return" => return None,
            _ => {
                let start = file.span(at).start;
                let declares = next > at;
                if !declares && first.is_none() {
                    first = Some(file.text[..start].matches('\n').count());
                }
                // To the next line that begins something outside of all blocks and brackets.
                let mut end = next;
                loop {
                    end = file.after(end);
                    if end >= file.tokens.len() {
                        break;
                    }
                    let between = &file.text[file.span(end - 1).end..file.span(end).start];
                    if between.contains('\n') {
                        break;
                    }
                }
                at = end;
            }
        }
    }
    first
}

#[cfg(test)]
#[path = "read_test.rs"]
mod tests;
