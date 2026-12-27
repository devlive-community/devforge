//! Completion, places and hover.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::file::{Decl, File, Kind, Span, TokenKind};
use crate::world::{Found, Type, World};

/// The most completions given at once; more are asked for as the word grows.
const MOST: usize = 300;

/// What the name at a place stands for.
#[derive(Debug, Clone)]
pub enum Symbol {
    Declared(Found),
    /// A variable: where it is first named, and its type.
    Local(Span, Option<Type>),
}

/// What is named at `offset` of the first file, and the name.
pub fn symbol(world: &World, offset: usize) -> Option<(Symbol, Span)> {
    let file = world.current();
    let at = file.token_at(offset)?;
    let span = file.span(at);
    let word = file.at(at);
    let declared = file.decls.iter().position(|decl| decl.name == span);
    if let Some(index) = declared {
        let file = Arc::clone(file);
        return Some((Symbol::Declared(Found { file, index }), span));
    }
    let called = file.at(at + 1) == "(";
    let found = |found: Found| Some((Symbol::Declared(found), span));
    if !matches!(file.kind(at)?, TokenKind::Word | TokenKind::Variable) {
        return None;
    }
    if let Some(import) = file.imports.iter().find(|i| i.name.touches(offset)) {
        return found(
            world
                .resolve(
                    file,
                    0,
                    &format!("{}{}", file.dialect.separator, import.full),
                    true,
                )?
                .clone(),
        );
    }
    if let Some(before) = world.receiver(file, at) {
        let on = world.type_of(file, before, 0);
        let member = on.and_then(|on| world.on(&on, word, called));
        if let Some(member) = member {
            return found(member);
        }
        // A part of a type's whole name.
        let mut start = at;
        while start >= 2 && file.at(start - 1) == file.dialect.separator && file.is_word(start - 2)
        {
            start -= 2;
        }
        let whole: String = (start..=at).map(|at| file.at(at)).collect();
        return found(world.resolve(file, span.start, &whole, true)?.clone());
    }
    let mut locals = file
        .locals
        .iter()
        .filter(|local| local.scope.touches(offset) && local.name.of(&file.text) == word);
    if let Some(first) = locals.next()
        && !called
    {
        // Its type is that after this place says it.
        let ty = world.local(file, word, span.end, 0);
        return Some((Symbol::Local(first.name, ty), span));
    }
    let own = file.dialect.own.contains(&word) || word == file.dialect.base;
    if own || word == file.dialect.this {
        let ty = Type {
            text: word.into(),
            file: Arc::clone(file),
            at: span.start,
            named: true,
        };
        return found(world.class_of(&ty)?);
    }
    let bare = world.bare(file, at, called)?;
    // `new Shop(` leads to how one is made.
    if bare.decl().kind.is_type()
        && called
        && let Some(made) = constructor(world, &bare)
    {
        return found(made);
    }
    found(bare)
}

fn constructor(world: &World, class: &Found) -> Option<Found> {
    let mut members = world.members(class).into_iter();
    members.find(|m| m.decl().kind == Kind::Constructor && m.decl().parent == Some(class.index))
}

/// Where what is at `offset` is declared: `[{path, start, end}]`.
pub fn definition(world: &World, offset: usize) -> Value {
    match symbol(world, offset) {
        Some((Symbol::Declared(found), _)) if !found.file.builtin => {
            let name = found.decl().name;
            json!([{ "path": found.file.path, "start": name.start, "end": name.end }])
        }
        Some((Symbol::Local(name, _), _)) => {
            json!([{ "path": world.current().path, "start": name.start, "end": name.end }])
        }
        _ => json!([]),
    }
}

/// `text` without the namespaces, where they are written because it means something elsewhere.
pub fn short(text: &str) -> String {
    if !text.contains("global::") {
        return text.to_string();
    }
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | ':');
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(word) {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let (name, after) = rest.split_at(rest.find(|c| !word(c)).unwrap_or(rest.len()));
        out.push_str(name.rsplit(['.', ':']).next().unwrap_or(name));
        rest = after;
    }
    out + rest
}

/// How a declaration is written, on a line.
pub(crate) fn header(file: &File, decl: &Decl) -> String {
    let end = decl.body.map_or(decl.span.end, |body| body.start);
    let written = Span::new(decl.span.start, end).of(&file.text);
    let written = written.trim_end_matches([';', ',']);
    let line = written.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(400) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line,
    }
}

/// What is said of what is at `offset`.
pub fn hover(world: &World, offset: usize) -> Value {
    let Some((symbol, span)) = symbol(world, offset) else {
        return Value::Null;
    };
    let name = world.current().dialect.name;
    let markdown = match symbol {
        Symbol::Local(at, ty) => {
            let Some(ty) = ty else {
                return Value::Null;
            };
            let word = at.of(&world.current().text);
            format!("```{name}\n{} {word}\n```", short(&ty.text))
        }
        Symbol::Declared(found) => {
            let decl = found.decl();
            let mut said = format!("```{name}\n{}\n```", header(&found.file, decl));
            let place = match decl.parent {
                Some(parent) => &found.file.decls[parent].full,
                None => &decl.full,
            };
            if !place.is_empty() {
                said.push_str(&format!("\n\n`{place}`"));
            }
            if !decl.doc.is_empty() {
                said.push_str(&format!("\n\n{}", decl.doc));
            }
            said
        }
    };
    json!({ "markdown": markdown, "start": span.start, "end": span.end })
}

/// Collects completions for the word at `span`, `typed` so far.
pub(crate) struct Offers<'w> {
    world: &'w World,
    pub span: Span,
    pub typed: String,
    /// Whether arguments are written already.
    called: bool,
    pub items: Vec<Value>,
    names: HashSet<(String, String)>,
    pub more: bool,
}

impl Offers<'_> {
    /// Whether the letters typed are in `name` in this order, the first at its start or at that
    /// of a word in it.
    pub fn fits(&self, name: &str) -> bool {
        let name = name.trim_start_matches('$');
        let typed = self.typed.trim_start_matches('$').to_lowercase();
        let Some(first) = typed.chars().next() else {
            return true;
        };
        let mut previous = '_';
        name.char_indices().any(|(at, c)| {
            let starts = previous == '_' || c.is_uppercase() && !previous.is_uppercase();
            previous = c;
            if !starts || c.to_lowercase().next() != Some(first) {
                return false;
            }
            let mut rest = name[at..].chars().flat_map(char::to_lowercase);
            typed.chars().all(|t| rest.any(|c| c == t))
        })
    }

    pub fn add(&mut self, label: &str, kind: &str, detail: Option<String>) -> Option<&mut Value> {
        let key = (label.to_string(), detail.clone().unwrap_or_default());
        if !self.fits(label) || self.names.contains(&key) {
            return None;
        }
        if self.items.len() >= MOST {
            self.more = true;
            return None;
        }
        self.names.insert(key);
        let item = json!({
            "label": label, "kind": kind, "detail": detail,
            "start": self.span.start, "end": self.span.end,
        });
        self.items.push(item);
        self.items.last_mut()
    }

    pub fn declared(&mut self, found: &Found, edit: Option<Value>) {
        let decl = found.decl();
        let kind = match decl.kind {
            Kind::Class | Kind::Trait => "class",
            Kind::Struct => "struct",
            Kind::Interface => "interface",
            Kind::Enum => "enum",
            Kind::Function => "function",
            Kind::Method => "method",
            Kind::Constructor => "constructor",
            Kind::Property => "property",
            Kind::Field => "field",
            Kind::Constant => "constant",
            Kind::Case => "enumMember",
        };
        let detail = if decl.kind.is_called() {
            let one = |p: &crate::Param| match &p.ty {
                Some(ty) => format!("{} {}", short(ty), p.name),
                None => p.name.clone(),
            };
            let params: Vec<String> = decl.params.iter().map(one).collect();
            let given = decl.ty.as_ref().map(|ty| format!(": {}", short(ty)));
            Some(format!(
                "({}){}",
                params.join(", "),
                given.unwrap_or_default()
            ))
        } else if decl.kind.is_type() {
            Some(decl.full.clone())
        } else {
            decl.ty.as_deref().map(short)
        };
        let name = found.name();
        // A property is declared with the sign of a variable and used without on an object.
        let stripped = self.span.start > 0 && !self.typed.starts_with('$');
        let on_type = {
            let file = self.world.current();
            let before = file
                .token_before(self.span.start)
                .map_or("", |at| file.at(at));
            file.dialect.on_type.contains(&before) && !file.dialect.on_object.contains(&before)
        };
        let name = if stripped && !on_type {
            name.trim_start_matches('$')
        } else {
            name
        };
        let called = decl.kind.is_called() && !self.called;
        let snippet = called && !decl.params.is_empty();
        let insert = match (called, snippet) {
            (true, true) => format!("{name}(${{0}})"),
            (true, false) if !self.world.current().dialect.bare_calls => format!("{name}()"),
            _ => name.to_string(),
        };
        let doc = decl.doc.clone();
        if let Some(item) = self.add(name, kind, detail) {
            item["insert"] = json!(insert);
            item["snippet"] = json!(snippet);
            if !doc.is_empty() {
                item["documentation"] = json!(doc);
            }
            if let Some(edit) = edit {
                item["edits"] = json!([edit]);
            }
        }
    }

    /// The types and functions that can be named here; those not known here yet are imported.
    fn named(&mut self, fits: impl Fn(Kind) -> bool) {
        let world = self.world;
        let file = world.current();
        let at = self.span.start;
        let mut all: Vec<&Found> = world
            .all()
            .filter(|found| fits(found.decl().kind) && self.fits(found.name()))
            .collect();
        let rank = |found: &Found| {
            (
                found.file.builtin,
                found.name().len(),
                found.decl().full.clone(),
            )
        };
        all.sort_by_cached_key(|found| rank(found));
        for found in all {
            let decl = found.decl();
            let types = decl.kind.is_type();
            let known = world.resolve(file, at, found.name(), types);
            match known {
                Some(known) if known.decl().full == decl.full => self.declared(found, None),
                // Its short name is another's here, or it is inside another type.
                Some(_) => {}
                None if !types || decl.parent.is_some() => {}
                None => {
                    let edit = import(file, &decl.full);
                    self.declared(found, Some(edit));
                }
            }
        }
    }

    pub fn words(&mut self, words: &[&str], kind: &str) {
        for word in words {
            self.add(word, kind, None);
        }
    }
}

/// The edit that imports the type `full`.
fn import(file: &File, full: &str) -> Value {
    let line = if file.text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let statement = (file.dialect.import)(full);
    let (at, insert) = match file.imports.last() {
        Some(last) => (last.statement.end, format!("{line}{statement}")),
        None if file.head == 0 => (0, format!("{statement}{line}{line}")),
        None => (file.head, format!("{line}{line}{statement}")),
    };
    json!({ "start": at, "end": at, "insert": insert })
}

/// Completions for the word at `offset`, none yet, and the token before it; none where nothing
/// is completed, as in comments.
pub(crate) fn offers(world: &World, offset: usize) -> Option<(Offers<'_>, Option<usize>)> {
    let file = world.current();
    let text = &file.text;
    if !text.is_char_boundary(offset) {
        return None;
    }
    let in_comment = |c: &Span| {
        let line = !c.of(text).starts_with("/*");
        c.start < offset && (offset < c.end || line && offset == c.end)
    };
    let in_token = |kind: TokenKind| {
        let inside =
            |t: &crate::Token| t.kind == kind && t.span.start < offset && offset < t.span.end;
        file.tokens.iter().any(inside)
    };
    let in_extra = |(span, _): &(Span, &str)| span.start < offset && offset < span.end;
    if file.comments.iter().any(in_comment)
        || in_token(TokenKind::Text)
        || file.extra.iter().any(in_extra)
        || file.foreign.iter().any(|span| span.touches(offset))
    {
        return None;
    }
    let is_name =
        |at: &usize| matches!(file.tokens[*at].kind, TokenKind::Word | TokenKind::Variable);
    let own = file.token_at(offset).filter(is_name);
    let own = own.filter(|at| file.span(*at).start < offset);
    if own.is_none()
        && let Some(last) = file.token_before(offset)
        && file.kind(last) == Some(TokenKind::Number)
        && file.span(last).end == offset
    {
        return None;
    }
    let span = own.map_or(Span::new(offset, offset), |at| file.span(at));
    let before = file.token_before(span.start);
    let next = own.map_or_else(|| before.map_or(0, |b| b + 1), |at| at + 1);
    let offers = Offers {
        world,
        span,
        typed: text[span.start..offset].to_string(),
        called: file.at(next) == "(" && file.span(next).start == span.end,
        items: Vec::new(),
        names: HashSet::new(),
        more: false,
    };
    Some((offers, before))
}

/// What can be written at `offset`: `{items, incomplete}`.
pub fn complete(world: &World, offset: usize) -> Value {
    let file = world.current();
    let dialect = file.dialect;
    let nothing = json!({ "items": [] });
    let Some((mut offers, before)) = offers(world, offset) else {
        return nothing;
    };
    let sign = before.map_or("", |at| file.at(at));
    let on_object = dialect.on_object.contains(&sign);
    if on_object || dialect.on_type.contains(&sign) {
        let on = before.and_then(|b| b.checked_sub(1));
        if let Some(on) = on.and_then(|on| world.type_of(file, on, 0)) {
            members(&mut offers, &on, offset);
        }
        if offers.items.is_empty() && dialect.separator == sign {
            inside(&mut offers, before);
        }
    } else if imported(file, offset) && dialect.bare_members {
        // Namespaces are imported, not types.
        let spaces = world.all().filter(|f| f.decl().kind.is_type());
        let first = |f: &Found| {
            let (space, _) = f.decl().full.split_once(dialect.separator)?;
            Some(space.to_string())
        };
        let spaces: std::collections::BTreeSet<String> = spaces.filter_map(first).collect();
        for space in spaces {
            offers.add(&space, "module", None);
        }
    } else if imported(file, offset) {
        for found in world.all().filter(|f| f.decl().kind.is_type()) {
            offers.add(&found.decl().full, "class", None);
        }
        offers
            .items
            .sort_by_key(|item| item["label"].as_str().unwrap_or_default().to_string());
    } else if offers.typed.starts_with('$') {
        locals(&mut offers, offset);
    } else if declares(file, before) {
        return nothing;
    } else if sign == "new" {
        offers.named(|kind| matches!(kind, Kind::Class | Kind::Struct));
    } else {
        if dialect.bare_members {
            locals(&mut offers, offset);
            if let Some(index) = file.around(offset, |decl| decl.kind.is_type()) {
                let class = Found {
                    file: Arc::clone(file),
                    index,
                };
                for member in world.members(&class) {
                    if member.decl().kind != Kind::Constructor {
                        offers.declared(&member, None);
                    }
                }
            }
        }
        offers.words(dialect.keywords, "keyword");
        offers.words(dialect.scalars, "keyword");
        offers.words(dialect.constants, "constant");
        offers.words(dialect.own, "keyword");
        offers.named(|_| true);
    }
    json!({ "items": offers.items, "incomplete": offers.more })
}

/// Whether what is written at `offset` is the name of an import.
fn imported(file: &File, offset: usize) -> bool {
    file.imports
        .iter()
        .any(|import| import.name.touches(offset))
}

/// Whether the name after token `before` is a new one.
fn declares(file: &File, before: Option<usize>) -> bool {
    let word = before.map_or("", |at| file.at(at));
    let dialect = file.dialect;
    // `Order order`: a type and the name of what has it.
    if dialect.bare_members
        && before.is_some_and(|at| file.is_word(at))
        && (word == "var" || dialect.scalars.contains(&word) || !dialect.keywords.contains(&word))
    {
        return true;
    }
    matches!(
        word,
        "class" | "interface" | "trait" | "enum" | "struct" | "record" | "namespace" | "function"
    ) || word == "const" && !dialect.bare_members
}

fn members(offers: &mut Offers<'_>, on: &Type, offset: usize) {
    let world = offers.world;
    let file = world.current();
    let Some(class) = world.class_of(on) else {
        return;
    };
    let mut own = file.around(offset, |decl| decl.kind.is_type());
    let mut within = false;
    let mut extends = false;
    while let Some(index) = own {
        within |= file.decls[index].full == class.decl().full;
        let around = Found {
            file: Arc::clone(file),
            index,
        };
        let mut lineage = world.lineage(&around).into_iter();
        extends |= lineage.any(|f| f.decl().full == class.decl().full);
        own = file.decls[index].parent;
    }
    // `parent::` and `self::` name methods of the object too.
    let word = on.text.as_str();
    let either = file.dialect.own.contains(&word) || word == file.dialect.base;
    for member in world.members(&class) {
        let decl = member.decl();
        let fits = match decl.is_static {
            Some(is) => is == on.named || either && decl.kind.is_called(),
            None => true,
        };
        let nested = decl.kind.is_type();
        let made = decl.kind == Kind::Constructor && word != file.dialect.base;
        if made
            || nested != (nested && on.named)
            || !nested && !fits
            || decl.hidden && !within
            || decl.guarded && !extends
        {
            continue;
        }
        offers.declared(&member, None);
    }
    for extension in world.extensions(on) {
        offers.declared(&extension, None);
    }
}

/// The types and namespaces in the namespace written before the separator at `sign`.
fn inside(offers: &mut Offers<'_>, sign: Option<usize>) {
    let world = offers.world;
    let file = world.current();
    let separator = file.dialect.separator;
    let Some(sign) = sign else {
        return;
    };
    // Names and separators in turn: two names one after the other are not one.
    let mut start = sign;
    while start >= 1
        && (file.at(start) == separator && file.is_word(start - 1)
            || file.is_word(start) && file.at(start - 1) == separator)
    {
        start -= 1;
    }
    let prefix: String = (start..=sign).map(|at| file.at(at)).collect();
    let mut found: Vec<&Found> = world
        .all()
        .filter(|f| f.decl().kind.is_type() && f.decl().full.starts_with(&prefix))
        .collect();
    found.sort_by_key(|f| f.decl().full.clone());
    for found in found {
        let rest = &found.decl().full[prefix.len()..];
        match rest.split_once(separator) {
            Some((space, _)) => {
                offers.add(space, "module", None);
            }
            None => offers.declared(found, None),
        }
    }
}

fn locals(offers: &mut Offers<'_>, offset: usize) {
    let world = offers.world;
    let file = world.current();
    let mut seen = HashSet::new();
    let mut known: Vec<_> = file
        .locals
        .iter()
        .filter(|local| local.scope.touches(offset) && local.name.end < offset)
        .collect();
    known.reverse();
    for local in known {
        let name = local.name.of(&file.text);
        if seen.insert(name) {
            let ty = world.local(file, name, offset, 0).map(|ty| ty.text);
            offers.add(name, "variable", ty.as_deref().map(short));
        }
    }
    let this = file.dialect.this;
    if this.starts_with('$') && file.around(offset, |decl| decl.kind.is_type()).is_some() {
        offers.add(this, "variable", None);
    }
}
