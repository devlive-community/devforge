//! Completion, places, hover and renaming in a document.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value as Json, json};

use crate::parse::{Definition, Kind, Span, TokenKind};
use crate::schema::{At, Member, Schema, Source, Type};
use crate::walk::{Found, Place, Shared, Target, fragments, walk};

/// Where a directive can be used.
const LOCATIONS: &[&str] = &[
    "QUERY",
    "MUTATION",
    "SUBSCRIPTION",
    "FIELD",
    "FRAGMENT_DEFINITION",
    "FRAGMENT_SPREAD",
    "INLINE_FRAGMENT",
    "VARIABLE_DEFINITION",
    "SCHEMA",
    "SCALAR",
    "OBJECT",
    "FIELD_DEFINITION",
    "ARGUMENT_DEFINITION",
    "INTERFACE",
    "UNION",
    "ENUM",
    "ENUM_VALUE",
    "INPUT_OBJECT",
    "INPUT_FIELD_DEFINITION",
];
const BEGINNINGS: &[&str] = &[
    "query",
    "mutation",
    "subscription",
    "fragment",
    "type",
    "interface",
    "input",
    "enum",
    "union",
    "scalar",
    "extend",
    "directive",
    "schema",
];
const EXTENDED: &[&str] = &[
    "type",
    "interface",
    "input",
    "enum",
    "union",
    "scalar",
    "schema",
];

/// The files a request is answered from.
#[derive(Debug)]
pub struct World {
    /// The one asked about first.
    pub sources: Vec<Arc<Source>>,
    pub schema: Schema,
    pub fragments: HashMap<String, Shared>,
}

/// Where something is declared, and how.
#[derive(Debug, Clone)]
struct Declared {
    at: At,
    whole: Span,
    about: String,
}

impl World {
    /// `sources` is never empty.
    pub fn new(sources: Vec<Arc<Source>>) -> Self {
        Self {
            schema: Schema::new(&sources),
            fragments: fragments(&sources),
            sources,
        }
    }

    pub fn current(&self) -> &Arc<Source> {
        &self.sources[0]
    }

    pub fn walk(&self, source: &Source) -> Found {
        walk(&source.text, &source.file, &self.schema, &self.fragments)
    }

    fn declared(&self, target: &Target) -> Option<Declared> {
        let member = |member: &Member| Declared {
            at: member.at.clone(),
            whole: member.whole,
            about: member.about.clone(),
        };
        let named = |args: &[Member], name: &str| args.iter().find(|a| a.name == name).map(member);
        Some(match target {
            Target::Type(name) => {
                let ty = self.schema.types.get(name)?;
                Declared {
                    at: ty.at.clone(),
                    whole: ty.whole,
                    about: ty.about.clone(),
                }
            }
            Target::Member { of, name } => member(self.schema.types.get(of)?.member(name)?),
            Target::Argument { of, field, name } => {
                named(&self.schema.types.get(of)?.member(field)?.args, name)?
            }
            Target::Directive(name) => {
                let directive = self.schema.directives.get(name)?;
                Declared {
                    at: directive.at.clone(),
                    whole: directive.whole,
                    about: directive.about.clone(),
                }
            }
            Target::DirectiveArgument { directive, name } => {
                named(&self.schema.directives.get(directive)?.args, name)?
            }
            Target::Fragment(name) => {
                let shared = self.fragments.get(name)?;
                Declared {
                    at: shared.at.clone(),
                    whole: shared.whole,
                    about: String::new(),
                }
            }
            Target::Variable { definition, name } => {
                let source = self.current();
                let Definition::Operation(operation) = source.file.definitions.get(*definition)?
                else {
                    return None;
                };
                let mut variables = operation.variables.iter();
                let variable = variables.find(|v| v.name.of(&source.text) == name)?;
                let sign = variable.name.start.saturating_sub(1);
                Declared {
                    at: At {
                        source: Arc::clone(source),
                        span: variable.name,
                    },
                    whole: Span {
                        start: sign,
                        end: variable.ty.span.end.max(variable.name.end),
                    },
                    about: String::new(),
                }
            }
        })
    }

    /// The type `of` and those that have to keep the field `name` the same as it: its
    /// interfaces, what else has these, and so on.
    fn family(&self, of: &str, name: &str) -> BTreeSet<String> {
        let mut family = BTreeSet::from([of.to_string()]);
        let types = &self.schema.types;
        if types
            .get(of)
            .is_none_or(|ty| !matches!(ty.kind, Kind::Object | Kind::Interface))
        {
            return family;
        }
        loop {
            let before = family.len();
            for ty in types.values() {
                let shares = |other: &str| {
                    types
                        .get(other)
                        .is_some_and(|other| other.member(name).is_some())
                };
                if !matches!(ty.kind, Kind::Object | Kind::Interface) || !shares(&ty.name) {
                    continue;
                }
                let linked: Vec<&String> = ty.others.iter().filter(|o| shares(o)).collect();
                if family.contains(&ty.name) {
                    family.extend(linked.into_iter().cloned());
                } else if linked.iter().any(|other| family.contains(*other)) {
                    family.insert(ty.name.clone());
                }
            }
            if family.len() == before {
                return family;
            }
        }
    }

    /// `target` and what has to be named like it.
    fn same(&self, target: &Target) -> Vec<Target> {
        match target {
            Target::Member { of, name } => {
                let family = self.family(of, name).into_iter();
                let same = |of| Target::Member {
                    of,
                    name: name.clone(),
                };
                family.map(same).collect()
            }
            Target::Argument { of, field, name } => {
                let family = self.family(of, field).into_iter();
                let same = |of| Target::Argument {
                    of,
                    field: field.clone(),
                    name: name.clone(),
                };
                family.map(same).collect()
            }
            _ => vec![target.clone()],
        }
    }
}

fn target(found: &Found, offset: usize) -> Option<(Span, Target)> {
    found
        .names
        .iter()
        .find(|(span, _)| span.touches(offset))
        .cloned()
}

/// Where what is at `offset` is declared: the file and the name in it.
pub fn definition(world: &World, offset: usize) -> Option<At> {
    let (_, target) = target(&world.walk(world.current()), offset)?;
    let declared = world.declared(&target)?;
    if declared.at.source.path.as_os_str().is_empty() {
        return None;
    }
    Some(declared.at)
}

/// Every place in the project that names what is at `offset`, by file.
pub fn references(world: &World, target: &Target) -> Vec<(Arc<Source>, Vec<Span>)> {
    let same = world.same(target);
    let local = matches!(target, Target::Variable { .. });
    let sources = if local {
        &world.sources[..1]
    } else {
        &world.sources
    };
    let places = sources
        .iter()
        .filter(|source| source.written)
        .map(|source| {
            let names = world.walk(source).names.into_iter();
            let mut spans: Vec<Span> = names
                .filter(|(_, t)| same.contains(t))
                .map(|(span, _)| span)
                .collect();
            spans.dedup();
            (Arc::clone(source), spans)
        });
    places.filter(|(_, spans)| !spans.is_empty()).collect()
}

/// Every place that names what is at `offset`.
pub fn references_at(world: &World, offset: usize) -> Vec<(Arc<Source>, Vec<Span>)> {
    let target = target(&world.walk(world.current()), offset);
    target
        .map(|(_, target)| references(world, &target))
        .unwrap_or_default()
}

/// The most lines of a declaration shown.
const SHOWN: usize = 30;

/// The declaration of what is at `offset`, and what is said of it.
pub fn hover(world: &World, offset: usize) -> Option<(String, Span)> {
    let (span, target) = target(&world.walk(world.current()), offset)?;
    let declared = world.declared(&target)?;
    let text = &declared.at.source.text;
    let from = text[..declared.whole.start]
        .rfind('\n')
        .map_or(0, |n| n + 1);
    let indent = &text[from..declared.whole.start];
    let lines = declared.whole.of(text).lines();
    let mut code: Vec<&str> = lines.map(|l| l.strip_prefix(indent).unwrap_or(l)).collect();
    if code.len() > SHOWN {
        code.truncate(SHOWN);
        code.push("…");
    }
    let mut markdown = format!("```graphql\n{}\n```", code.join("\n"));
    match &target {
        Target::Member { of, name } => markdown.push_str(&format!("\n\n`{of}.{name}`")),
        Target::Argument { of, field, .. } => markdown.push_str(&format!("\n\n`{of}.{field}`")),
        _ => {}
    }
    if !declared.about.is_empty() {
        markdown.push_str(&format!("\n\n{}", declared.about));
    }
    Some((markdown, span))
}

fn item(label: &str, kind: &str, insert: &str, detail: &str, span: Span) -> Json {
    let mut item = json!({
        "label": label, "kind": kind, "insert": insert, "start": span.start, "end": span.end,
    });
    if !detail.is_empty() {
        item["detail"] = json!(detail);
    }
    item
}

fn words(words: &[&str], after: &str, span: Span) -> Vec<Json> {
    let one = |word: &&str| item(word, "keyword", &format!("{word}{after}"), "", span);
    words.iter().map(one).collect()
}

fn types(schema: &Schema, span: Span, accepts: impl Fn(&Type) -> bool) -> Vec<Json> {
    let mut types: Vec<&Type> = schema.types.values().filter(|ty| accepts(ty)).collect();
    types.sort_by(|a, b| a.name.cmp(&b.name));
    let one = |ty: &&Type| {
        let kind = match ty.kind {
            Kind::Enum => "enum",
            Kind::Interface | Kind::Union => "interface",
            _ => "class",
        };
        let about = ty.about.lines().next().unwrap_or_default();
        item(&ty.name, kind, &ty.name, about, span)
    };
    types.iter().map(one).collect()
}

/// The values that can be given as the type `of`.
fn values(world: &World, definition: Option<&Definition>, of: &str, span: Span) -> Vec<Json> {
    let mut items = Vec::new();
    match world.schema.types.get(of) {
        Some(ty) if ty.kind == Kind::Enum => {
            let one = |m: &Member| item(&m.name, "constant", &m.name, of, span);
            items.extend(ty.members.iter().map(one));
        }
        Some(ty) if ty.kind == Kind::Input => items.push(item("{}", "value", "{ ", of, span)),
        _ if of == "Boolean" => items.extend(words(&["true", "false"], "", span)),
        _ => {}
    }
    items.extend(variables(world, definition, of, true, span));
    items
}

/// The variables of the operation `definition`, those of the type `of` first.
fn variables(
    world: &World,
    definition: Option<&Definition>,
    of: &str,
    sign: bool,
    span: Span,
) -> Vec<Json> {
    let Some(Definition::Operation(operation)) = definition else {
        return Vec::new();
    };
    let text = &world.current().text;
    let mut known: Vec<_> = operation.variables.iter().collect();
    known.sort_by_key(|v| v.ty.name.of(text) != of);
    let one = |v: &&crate::parse::Variable| {
        let name = v.name.of(text);
        let label = format!("${name}");
        let insert = if sign { &label } else { name };
        let mut made = item(&label, "variable", insert, v.ty.span.of(text), span);
        made["filter"] = json!(insert);
        made
    };
    known.iter().map(one).collect()
}

/// What can be written at `offset`.
pub fn complete(world: &World, offset: usize) -> Vec<Json> {
    let current = world.current();
    let (text, file) = (&current.text, &current.file);
    if !text.is_char_boundary(offset) {
        return Vec::new();
    }
    let in_comment = |c: &Span| c.start < offset && offset <= c.end;
    let in_text = |t: &crate::parse::Token| {
        t.kind == TokenKind::Text && t.span.start < offset && offset < t.span.end
    };
    if file.comments.iter().any(in_comment) || file.tokens.iter().any(in_text) {
        return Vec::new();
    }
    let named = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let start = text[..offset].trim_end_matches(named).len();
    let span = Span { start, end: offset };
    let typed = span.of(text);
    let tokens = file.tokens.iter().take_while(|t| t.span.start < start);
    let before: Vec<(usize, &str)> = tokens.map(|t| (t.span.start, t.span.of(text))).collect();
    let back = |n: usize| {
        let at = before.len().checked_sub(n);
        at.and_then(|at| before.get(at))
            .map_or("", |(_, word)| *word)
    };
    let around = |d: &&Definition| {
        let span = match d {
            Definition::Type(def) => def.span,
            Definition::Directive(def) => def.span,
            Definition::Schema { span, .. } => *span,
            Definition::Operation(operation) => operation.span,
            Definition::Fragment(fragment) => fragment.span,
        };
        span.start <= start && offset <= span.end
    };
    let definition = file.definitions.iter().find(around);
    let schema = &world.schema;
    let found = world.walk(current);
    let holds = |(at, _): &&(Span, Place)| at.start <= start && offset <= at.end;
    let inner = found.places.iter().filter(holds);
    let place = inner.min_by_key(|(at, _)| (at.end - at.start, std::cmp::Reverse(at.start)));
    // Whether a parenthesis is open since the place began.
    let from = place.map_or(0, |(at, _)| at.start);
    let depth =
        before
            .iter()
            .filter(|(at, _)| *at >= from)
            .fold(0, |depth, (_, word)| match *word {
                "(" => depth + 1,
                ")" => depth - 1,
                "}" if place.is_none() => 0,
                _ => depth,
            });
    let in_args = depth > 0;
    if back(1) == "@" {
        let mut known: Vec<_> = schema.directives.values().collect();
        known.sort_by(|a, b| a.name.cmp(&b.name));
        let one = |d: &&crate::schema::Directive| item(&d.name, "function", &d.name, "", span);
        return known.iter().map(one).collect();
    }
    let of_type = matches!(back(1), ":" | "[");
    match place.map(|(_, place)| place) {
        Some(Place::Variables) if of_type => types(schema, span, Type::is_given),
        Some(Place::Variables) => Vec::new(),
        Some(Place::Declared(Kind::Enum)) => Vec::new(),
        Some(Place::Declared(kind)) if of_type => {
            let given = *kind == Kind::Input || in_args;
            types(schema, span, |ty| {
                if given {
                    ty.is_given()
                } else {
                    ty.kind != Kind::Input
                }
            })
        }
        Some(Place::Declared(_)) => Vec::new(),
        Some(Place::Value(of)) if back(1) == "$" => variables(world, definition, of, false, span),
        Some(Place::Value(of)) => values(world, definition, of, span),
        Some(Place::Names { of, given }) => {
            let left = of
                .iter()
                .filter(|(name, _)| name == typed || !given.contains(name));
            let one = |(name, ty): &(String, String)| {
                item(name, "property", &format!("{name}: "), ty, span)
            };
            left.map(one).collect()
        }
        Some(Place::Selection(of)) => {
            let ty = of.as_ref().and_then(|of| schema.types.get(of));
            let possible = of
                .as_ref()
                .map(|of| schema.possible(of))
                .unwrap_or_default();
            let meets = |other: &str| {
                ty.is_none()
                    || schema
                        .possible(other)
                        .iter()
                        .any(|name| possible.contains(name))
            };
            if back(1) == "on" && back(2) == "..." {
                return types(schema, span, |ty| ty.has_parts() && meets(&ty.name));
            }
            if back(1) == "..." {
                let mut spreads: Vec<_> = world.fragments.iter().collect();
                spreads.retain(|(_, shared)| meets(&shared.on));
                spreads.sort_by_key(|(name, _)| *name);
                let one = |(name, shared): &(&String, &Shared)| {
                    item(name, "function", name, &shared.on, span)
                };
                let mut items: Vec<Json> = spreads.iter().map(one).collect();
                items.extend(words(&["on"], " ", span));
                return items;
            }
            let fields = ty.map(|ty| ty.members.as_slice()).unwrap_or_default();
            let one = |m: &Member| item(&m.name, "field", &m.name, &m.shown, span);
            let mut items: Vec<Json> = fields.iter().map(one).collect();
            items.push(item("__typename", "field", "__typename", "String!", span));
            items
        }
        None => outside(schema, definition, &before, in_args, text, span),
    }
}

/// What can be written where no block is.
fn outside(
    schema: &Schema,
    definition: Option<&Definition>,
    before: &[(usize, &str)],
    in_args: bool,
    text: &str,
    span: Span,
) -> Vec<Json> {
    let line = text[..span.start].rfind('\n').map_or(0, |n| n + 1);
    let words_before: Vec<&str> = before.iter().map(|(_, word)| *word).collect();
    // The words since this definition began.
    let begins = |w: &&str| BEGINNINGS.contains(w);
    let from = words_before.iter().rposition(begins).unwrap_or(0);
    let statement = &words_before[from..];
    match statement {
        [.., "extend"] => return words(EXTENDED, " ", span),
        ["fragment", _] => return words(&["on"], " ", span),
        ["fragment", _, "on"] => return types(schema, span, Type::has_parts),
        ["type" | "interface", _, "implements", .., "&"]
        | ["type" | "interface", _, "implements"] => {
            return types(schema, span, |ty| ty.kind == Kind::Interface);
        }
        ["union", .., "=" | "|"] => return types(schema, span, |ty| ty.kind == Kind::Object),
        ["directive", .., ":" | "["] if in_args => return types(schema, span, Type::is_given),
        ["directive", .., "on" | "|"] => return words(LOCATIONS, "", span),
        ["schema", .., ":"] => return types(schema, span, |ty| ty.kind == Kind::Object),
        ["schema", "{"] if definition.is_some() => {
            return words(&["query", "mutation", "subscription"], ": ", span);
        }
        _ => {}
    }
    let alone = text[line..span.start].trim().is_empty();
    if alone && matches!(words_before.last(), None | Some(&"}")) {
        return words(BEGINNINGS, " ", span);
    }
    if alone && !in_args && text[..line].ends_with("\n\n") {
        return words(BEGINNINGS, " ", span);
    }
    Vec::new()
}

/// Whether the declaration of what is renamed can be changed.
fn changeable(declared: &Declared) -> bool {
    declared.at.source.written
}

/// `{start, end, name}`, `{problem}` or null.
pub fn prepare_rename(world: &World, offset: usize) -> Json {
    let Some((span, target)) = target(&world.walk(world.current()), offset) else {
        return Json::Null;
    };
    let name = span.of(&world.current().text);
    // A variable of a fragment is declared where the fragment is used.
    let own = matches!(target, Target::Variable { .. });
    match world.declared(&target) {
        Some(declared) if !changeable(&declared) => json!({ "problem": "rename.not-in-project" }),
        None if !own => Json::Null,
        _ => json!({ "start": span.start, "end": span.end, "name": name }),
    }
}

fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// What already has the name `name` where `target` is.
fn taken(world: &World, target: &Target, name: &str) -> Option<At> {
    let of_args = |args: &[Member]| args.iter().find(|a| a.name == name).map(|a| a.at.clone());
    let schema = &world.schema;
    match target {
        Target::Type(_) => schema.types.get(name).map(|ty| ty.at.clone()),
        Target::Member { of, name: old } => {
            let family = world.family(of, old);
            let mut types = family.iter().filter_map(|of| schema.types.get(of));
            types.find_map(|ty| ty.member(name).map(|m| m.at.clone()))
        }
        Target::Argument { of, field, .. } => of_args(&schema.types.get(of)?.member(field)?.args),
        Target::Directive(_) => schema.directives.get(name).map(|d| d.at.clone()),
        Target::DirectiveArgument { directive, .. } => {
            of_args(&schema.directives.get(directive)?.args)
        }
        Target::Fragment(_) => world.fragments.get(name).map(|shared| shared.at.clone()),
        Target::Variable { definition, .. } => {
            let other = Target::Variable {
                definition: *definition,
                name: name.to_string(),
            };
            world.declared(&other).map(|declared| declared.at)
        }
    }
}

/// The change set that names what is at `offset` `name`; `{problem}` or null.
pub fn rename(world: &World, offset: usize, name: &str) -> Json {
    let found = world.walk(world.current());
    let Some((span, target)) = target(&found, offset) else {
        return Json::Null;
    };
    let declared = world.declared(&target);
    if declared
        .as_ref()
        .is_some_and(|declared| !changeable(declared))
    {
        return json!({ "problem": "rename.not-in-project" });
    }
    if !is_name(name) {
        return json!({ "problem": "rename.invalid-name" });
    }
    let old = span.of(&world.current().text);
    let conflict = |path: &Path, span: Span, severity: &str, key: &str, name: &str| {
        json!({
            "severity": severity, "key": key, "params": { "name": name },
            "path": path, "start": span.start, "end": span.end,
        })
    };
    let mut conflicts = Vec::new();
    if let Some(at) = taken(world, &target, name).filter(|_| name != old) {
        conflicts.push(conflict(
            &at.source.path,
            at.span,
            "error",
            "rename.exists",
            name,
        ));
    }
    let (path, at) = match &declared {
        Some(declared) => (&declared.at.source.path, declared.at.span),
        None => (&world.current().path, span),
    };
    let warning = match &target {
        Target::Variable { .. } if found.lent.contains(&target) || declared.is_none() => {
            Some("rename.variable-shared")
        }
        Target::Variable { .. } => None,
        Target::Fragment(_) => Some("rename.fragment"),
        _ => Some("rename.schema"),
    };
    conflicts.extend(warning.map(|key| conflict(path, at, "warning", key, old)));
    // Two services of one project may each have a type of this name.
    if let Target::Type(of) | Target::Member { of, .. } | Target::Argument { of, .. } = &target {
        let mut twice = world.sources.iter().flat_map(|source| {
            let types = source.file.definitions.iter().filter_map(|d| match d {
                Definition::Type(def) if !def.extends => Some(def.name),
                _ => None,
            });
            types
                .filter(|n| n.of(&source.text) == of)
                .map(|n| (source, n))
                .collect::<Vec<_>>()
        });
        if let Some((source, at)) = twice.nth(1) {
            conflicts.push(conflict(
                &source.path,
                at,
                "warning",
                "rename.declared-twice",
                of,
            ));
        }
    }
    let edits = |spans: Vec<Span>| -> Vec<Json> {
        let edit = |s: Span| json!({ "start": s.start, "end": s.end, "old": old, "text": name, "category": "code" });
        spans.into_iter().map(edit).collect()
    };
    let changes: Vec<Json> = references(world, &target)
        .into_iter()
        .map(
            |(source, spans)| json!({ "path": source.path, "kind": "edit", "edits": edits(spans) }),
        )
        .collect();
    json!({
        "title": "rename.title",
        "titleParams": { "from": old, "to": name },
        "changes": changes,
        "conflicts": conflicts,
    })
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
