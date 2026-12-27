//! Completion, places and hover for languages that write no types. What an expression is, the
//! language tells where it can ([`TypeOf`]: `Order.new`, `require("order")`); of anything else
//! members are found by their names alone, in the whole project.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::file::{Decl, File, Kind, Local, Span, TokenKind};
use crate::service::{self, Offers};
use crate::world::{Found, World};

/// The most places one name leads to.
const PLACES: usize = 20;
/// How far an expression is followed through what gives it.
pub const DEPTH: usize = 12;

/// The class of an expression.
#[derive(Debug, Clone)]
pub struct Meant {
    pub class: Found,
    /// It names the class itself, not an object of it.
    pub named: bool,
}

/// What the expression is whose last token is the one given, in the file given. The number says
/// how deep the question is already.
pub type TypeOf = fn(&World, &Arc<File>, usize, usize) -> Option<Meant>;

/// The files a request is answered from, and how the language reads expressions.
#[derive(Debug)]
pub struct Names<'w> {
    pub world: &'w World,
    pub type_of: TypeOf,
}

/// What a name stands for.
enum Symbol {
    Declared(Vec<Found>),
    /// Where a variable is first named, and what it is.
    Local(Span, Option<Meant>),
}

/// The variables called `word` that are known at `offset`, the nearest before it first.
pub fn locals<'f>(file: &'f File, word: &str, offset: usize) -> Vec<&'f Local> {
    let mut all: Vec<&Local> = visible(file, offset)
        .filter(|local| local.name.of(&file.text) == word)
        .collect();
    all.sort_by_key(|local| {
        let start = local.name.start;
        (start > offset, start.abs_diff(offset))
    });
    all
}

/// The variables known at `offset`. Those of objects may be written further down.
fn visible(file: &File, offset: usize) -> impl Iterator<Item = &Local> {
    let function = |at: usize| file.around(at, |decl| decl.kind.is_called());
    let here = function(offset);
    file.locals.iter().filter(move |local| {
        let start = local.name.start;
        let object = file.text[start..].starts_with(['@', '$']);
        let known = local.scope.touches(offset);
        // Where blocks are no scopes of their own, methods are.
        let same = !file.dialect.bare_calls || function(start) == here;
        known && (object || start <= offset && same)
    })
}

/// The class of the variable `word` at `offset`.
pub fn local(
    names: &Names<'_>,
    file: &Arc<File>,
    word: &str,
    offset: usize,
    depth: usize,
) -> Option<Meant> {
    let found = locals(file, word, offset);
    found.into_iter().find_map(|local| {
        if let Some(ty) = &local.ty {
            let class = names.world.resolve(file, local.name.start, ty, true)?;
            return Some(Meant {
                class: class.clone(),
                named: false,
            });
        }
        // `order = order.next` says nothing of itself.
        let value = local.value.filter(|_| depth < DEPTH)?;
        (names.type_of)(names.world, file, value, depth + 1)
    })
}

/// How a member is called: the last part of its name.
fn is_member(found: &Found) -> bool {
    found.decl().parent.is_some()
}

/// Whether `found` can be named in the file the request is about.
fn reachable(world: &World, found: &Found) -> bool {
    !found.decl().hidden || Arc::ptr_eq(&found.file, world.current())
}

fn constructor(world: &World, class: &Found) -> Option<Found> {
    let mut members = world.members(class).into_iter();
    members.find(|member| member.decl().kind == Kind::Constructor)
}

/// The members called `word` of anything in the project.
fn anywhere(world: &World, word: &str) -> Vec<Found> {
    let all = world.files.iter().filter(|file| !file.builtin);
    let all = all.flat_map(|file| {
        let named = |(_, decl): &(usize, &Decl)| decl.parent.is_some() && file.name(decl) == word;
        let own = file.decls.iter().enumerate().filter(named);
        own.map(|(index, _)| Found {
            file: Arc::clone(file),
            index,
        })
    });
    all.take(PLACES).collect()
}

impl Names<'_> {
    fn symbol(&self, offset: usize) -> Option<(Symbol, Span)> {
        let world = self.world;
        let file = world.current();
        let at = file.token_at(offset)?;
        let span = file.span(at);
        let word = file.at(at);
        let of = |index: usize| Found {
            file: Arc::clone(file),
            index,
        };
        let found =
            |found: Vec<Found>| (!found.is_empty()).then_some((Symbol::Declared(found), span));
        if let Some(index) = file.decls.iter().position(|decl| decl.name == span) {
            return found(vec![of(index)]);
        }
        if !matches!(file.kind(at)?, TokenKind::Word | TokenKind::Variable) {
            return None;
        }
        if let Some(before) = world.receiver(file, at) {
            if let Some(on) = (self.type_of)(world, file, before, 0) {
                if let Some(member) = world.member(&on.class, word, true) {
                    return found(vec![member]);
                }
                if on.named && word == "new" {
                    let made = constructor(world, &on.class).unwrap_or(on.class);
                    return found(vec![made]);
                }
            }
            if let Some(named) = (self.type_of)(world, file, at, 0).filter(|ty| ty.named) {
                return found(vec![named.class]);
            }
            return found(anywhere(world, word));
        }
        let called = file.at(at + 1) == "(";
        if !called && let Some(first) = locals(file, word, offset).into_iter().map(|l| l.name).min()
        {
            let ty = local(self, file, word, span.end, 0);
            return Some((Symbol::Local(first, ty), span));
        }
        if word == file.dialect.this {
            return found(vec![(self.type_of)(world, file, at, 0)?.class]);
        }
        if file.dialect.keywords.contains(&word) {
            return None;
        }
        if let Some(member) = self.bare(file, at) {
            return found(vec![member]);
        }
        found(anywhere(world, word))
    }

    /// What a name with nothing before it stands for: a member of the type around where the
    /// language calls them so, a function or a type.
    pub fn bare(&self, file: &Arc<File>, at: usize) -> Option<Found> {
        let word = file.at(at);
        let start = file.span(at).start;
        if file.dialect.bare_calls
            && let Some(index) = file.around(start, |decl| decl.kind.is_type())
        {
            let class = Found {
                file: Arc::clone(file),
                index,
            };
            let member = self.world.member(&class, word, true);
            if let Some(member) = member.filter(|member| member.decl().kind.is_called()) {
                return Some(member);
            }
        }
        let own = file
            .decls
            .iter()
            .position(|decl| decl.parent.is_none() && file.name(decl) == word);
        if let Some(index) = own {
            let file = Arc::clone(file);
            return Some(Found { file, index });
        }
        let resolve = |types: bool| self.world.resolve(file, start, word, types);
        resolve(false).or_else(|| resolve(true)).cloned()
    }

    /// Where what is at `offset` is declared: `[{path, start, end}]`.
    pub fn definition(&self, offset: usize) -> Value {
        let places: Vec<Value> = match self.symbol(offset) {
            Some((Symbol::Declared(found), _)) => found
                .iter()
                .filter(|found| !found.file.builtin)
                .map(|found| {
                    let name = found.decl().name;
                    json!({ "path": found.file.path, "start": name.start, "end": name.end })
                })
                .collect(),
            Some((Symbol::Local(name, _), _)) => {
                let path = &self.world.current().path;
                vec![json!({ "path": path, "start": name.start, "end": name.end })]
            }
            None => Vec::new(),
        };
        json!(places)
    }

    /// What is said of what is at `offset`.
    pub fn hover(&self, offset: usize) -> Value {
        let file = self.world.current();
        let language = file.dialect.name;
        let (markdown, span) = match self.symbol(offset) {
            Some((Symbol::Local(at, Some(ty)), span)) => {
                let word = at.of(&file.text);
                let said = format!("```{language}\n{word}\n```\n\n`{}`", ty.class.decl().full);
                (said, span)
            }
            // Of several with one name, nothing tells which is meant.
            Some((Symbol::Declared(found), span)) if found.len() == 1 => {
                let decl = found[0].decl();
                let header = service::header(&found[0].file, decl);
                let mut said = format!("```{language}\n{header}\n```");
                let place = decl.parent.map(|parent| &found[0].file.decls[parent].full);
                if let Some(place) = place {
                    said.push_str(&format!("\n\n`{place}`"));
                }
                if !decl.doc.is_empty() {
                    said.push_str(&format!("\n\n{}", decl.doc));
                }
                (said, span)
            }
            _ => return Value::Null,
        };
        json!({ "markdown": markdown, "start": span.start, "end": span.end })
    }

    /// What can be written at `offset`: `{items, incomplete}`.
    pub fn complete(&self, offset: usize) -> Value {
        let world = self.world;
        let file = world.current();
        let dialect = file.dialect;
        let nothing = json!({ "items": [] });
        let Some((mut offers, before)) = service::offers(world, offset) else {
            return nothing;
        };
        let sign = before.map_or("", |at| file.at(at));
        if dialect.on_object.contains(&sign) || dialect.on_type.contains(&sign) {
            let on = before.and_then(|at| at.checked_sub(1));
            // `:` at the start of a line, or after another sign, belongs to nothing.
            let Some(on) = on else {
                return nothing;
            };
            match (self.type_of)(world, file, on, 0) {
                Some(on) => self.members(&mut offers, &on, sign),
                None => self.any_member(&mut offers, sign),
            }
        } else if matches!(sign, "class" | "def" | "function" | "module") {
            return nothing;
        } else {
            self.variables(&mut offers, offset);
            if !offers.typed.starts_with(['@', '$']) {
                self.names(&mut offers, offset);
            }
        }
        json!({ "items": offers.items, "incomplete": offers.more })
    }

    fn members(&self, offers: &mut Offers<'_>, on: &Meant, sign: &str) {
        let world = self.world;
        let file = world.current();
        let own = file.around(offers.span.start, |decl| decl.kind.is_type());
        let within = own.is_some_and(|index| file.decls[index].full == on.class.decl().full);
        let calls = sign == ":";
        for member in world.members(&on.class) {
            let decl = member.decl();
            let other = decl.is_static.is_some_and(|is| is != on.named);
            let guarded = (decl.hidden || decl.guarded) && !within;
            let made = decl.kind == Kind::Constructor;
            if made || other && !decl.kind.is_type() || guarded || calls && !decl.kind.is_called() {
                continue;
            }
            offers.declared(&member, None);
        }
        if on.named && dialect_makes(file) && world.member(&on.class, "new", true).is_none() {
            let made = constructor(world, &on.class);
            let params = made.map(|made| {
                let params = made.decl().params.iter().map(|p| p.name.clone());
                params.collect::<Vec<_>>().join(", ")
            });
            let detail = params.clone().map(|params| format!("({params})"));
            if let Some(item) = offers.add("new", "constructor", detail) {
                let given = params.is_some_and(|params| !params.is_empty());
                item["insert"] = json!(if given { "new(${0})" } else { "new" });
                item["snippet"] = json!(given);
            }
        }
    }

    /// Of something nothing is known of: what the project calls on anything, then what the
    /// language brings.
    fn any_member(&self, offers: &mut Offers<'_>, sign: &str) {
        let mut seen = HashSet::new();
        for builtin in [false, true] {
            if builtin && offers.typed.len() < 2 {
                offers.more = true;
                break;
            }
            for file in self.world.files.iter().filter(|f| f.builtin == builtin) {
                for (index, decl) in file.decls.iter().enumerate() {
                    let skip = decl.kind == Kind::Constructor
                        || decl.kind.is_type()
                        || decl.hidden
                        || decl.guarded
                        || decl.is_static == Some(true)
                        || sign == ":" && !decl.kind.is_called();
                    let found = Found {
                        file: Arc::clone(file),
                        index,
                    };
                    if !skip && is_member(&found) && seen.insert(found.name().to_string()) {
                        offers.declared(&found, None);
                    }
                }
            }
        }
    }

    fn variables(&self, offers: &mut Offers<'_>, offset: usize) {
        let file = self.world.current();
        let typed = offers.span;
        let mut seen = HashSet::new();
        for known in visible(file, offset) {
            let name = known.name.of(&file.text);
            // Not the word being written.
            if known.name != typed && offers.fits(name) && seen.insert(name) {
                let ty = local(self, file, name, offset, 0);
                offers.add(name, "variable", ty.map(|ty| ty.class.decl().full.clone()));
            }
        }
    }

    fn names(&self, offers: &mut Offers<'_>, offset: usize) {
        let world = self.world;
        let file = world.current();
        let dialect = file.dialect;
        if dialect.bare_calls
            && let Some(index) = file.around(offset, |decl| decl.kind.is_type())
        {
            let class = Found {
                file: Arc::clone(file),
                index,
            };
            for member in world.members(&class) {
                if member.decl().kind != Kind::Constructor && !member.file.builtin {
                    offers.declared(&member, None);
                }
            }
        }
        offers.words(dialect.keywords, "keyword");
        offers.words(dialect.constants, "constant");
        offers.words(&[dialect.this], "keyword");
        let mut all: Vec<&Found> = world
            .all()
            .filter(|found| reachable(world, found) && offers.fits(found.name()))
            // What is in another type is named with it.
            .filter(|found| {
                let known = || world.resolve(file, offset, found.name(), true).is_some();
                !is_member(found) || known()
            })
            .collect();
        all.sort_by_cached_key(|found| {
            let decl = found.decl();
            (found.file.builtin, found.name().len(), decl.full.clone())
        });
        for found in all {
            offers.declared(found, None);
        }
    }
}

/// Whether objects are made with `new`, called on a type.
fn dialect_makes(file: &File) -> bool {
    file.dialect.bare_calls
}
