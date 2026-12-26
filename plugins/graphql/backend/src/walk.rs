//! One look at a document with the schema at hand: what each name in it stands for, what is
//! wrong, and what can be written where.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Map, Value as Json, json};

use crate::parse::{
    Applied, Args, Definition, Field, File, Fragment, Kind, Operation, Selected, Selection, Span,
    TypeDef, TypeRef, Value,
};
use crate::schema::{At, Member, Schema, Source, Type};

/// What a name stands for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    Type(String),
    /// A field of a type, or a value of an enum.
    Member {
        of: String,
        name: String,
    },
    Argument {
        of: String,
        field: String,
        name: String,
    },
    Directive(String),
    DirectiveArgument {
        directive: String,
        name: String,
    },
    Fragment(String),
    /// Of the definition with this number in its file.
    Variable {
        definition: usize,
        name: String,
    },
}

/// What is written at a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Fields of the type.
    Selection(Option<String>),
    /// Names of these, but those given already.
    Names {
        of: Vec<(String, String)>,
        given: Vec<String>,
    },
    /// A value of the type.
    Value(String),
    /// The variables of an operation.
    Variables,
    /// The fields of a type of this kind being declared.
    Declared(Kind),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Problem {
    pub start: usize,
    pub end: usize,
    pub severity: &'static str,
    pub key: &'static str,
    pub params: Map<String, Json>,
}

/// A fragment some file of the project defines.
#[derive(Debug, Clone)]
pub struct Shared {
    pub at: At,
    pub on: String,
    pub whole: Span,
}

/// The fragments of `sources`; of two with one name the first counts.
pub fn fragments(sources: &[Arc<Source>]) -> HashMap<String, Shared> {
    let mut found = HashMap::new();
    for source in sources {
        for definition in &source.file.definitions {
            if let Definition::Fragment(Fragment { name, on, span, .. }) = definition {
                let shared = || Shared {
                    at: At {
                        source: Arc::clone(source),
                        span: *name,
                    },
                    on: on.of(&source.text).to_string(),
                    whole: *span,
                };
                found
                    .entry(name.of(&source.text).to_string())
                    .or_insert_with(shared);
            }
        }
    }
    found
}

/// What was found of a document.
#[derive(Debug, Default)]
pub struct Found {
    pub names: Vec<(Span, Target)>,
    pub problems: Vec<Problem>,
    /// Where what can be written: the innermost holds.
    pub places: Vec<(Span, Place)>,
    /// The variables of operations that fragments they spread use too.
    pub lent: HashSet<Target>,
}

struct Walk<'a> {
    text: &'a str,
    schema: &'a Schema,
    fragments: &'a HashMap<String, Shared>,
    definition: usize,
    /// The variables of the operation, by name with their type; `None` in a fragment, whose
    /// variables those that use it declare.
    variables: Option<HashMap<&'a str, &'a TypeRef>>,
    used: HashSet<&'a str>,
    /// The fragments spread in the definition.
    spread: HashSet<&'a str>,
    found: Found,
}

/// What names the arguments of something: a field or a directive.
struct Owner<'s> {
    target: &'s dyn Fn(String) -> Target,
    args: &'s [Member],
    name: &'s str,
}

impl<'a> Walk<'a> {
    fn problem(&mut self, span: Span, severity: &'static str, key: &'static str, params: Json) {
        self.found.problems.push(Problem {
            start: span.start,
            end: span.end,
            severity,
            key,
            params: params.as_object().cloned().unwrap_or_default(),
        });
    }

    fn name(&mut self, span: Span, target: Target) {
        if span.start < span.end {
            self.found.names.push((span, target));
        }
    }

    fn type_name(&mut self, span: Span) {
        let name = span.of(self.text);
        if name.is_empty() {
            return;
        }
        self.name(span, Target::Type(name.to_string()));
        if self.schema.is_known() && !self.schema.types.contains_key(name) {
            self.problem(
                span,
                "error",
                "graphql.unknown-type",
                json!({ "name": name }),
            );
        }
    }

    fn value(&mut self, value: &'a Value, of: &str) {
        let schema = self.schema;
        let ty = schema.types.get(of);
        match value {
            Value::Variable(span) => {
                let name = span.of(self.text);
                let target = Target::Variable {
                    definition: self.definition,
                    name: name.to_string(),
                };
                self.name(*span, target);
                self.used.insert(name);
                let declared = self
                    .variables
                    .as_ref()
                    .is_none_or(|all| all.contains_key(name));
                if !declared && !name.is_empty() {
                    let params = json!({ "name": name });
                    self.problem(*span, "error", "graphql.unknown-variable", params);
                }
            }
            Value::Name(span) => {
                let name = span.of(self.text);
                let Some(ty) = ty.filter(|ty| ty.kind == Kind::Enum && name != "null") else {
                    return;
                };
                let target = Target::Member {
                    of: of.to_string(),
                    name: name.to_string(),
                };
                self.name(*span, target);
                if ty.member(name).is_none() {
                    let params = json!({ "name": name, "type": of });
                    self.problem(*span, "error", "graphql.unknown-value", params);
                }
            }
            Value::List { body, items } => {
                self.found
                    .places
                    .push((*body, Place::Value(of.to_string())));
                for item in items {
                    self.value(item, of);
                }
            }
            Value::Object { body, given } => {
                let Some(ty) = ty.filter(|ty| ty.kind == Kind::Input) else {
                    for (_, value) in given {
                        self.value(value, "");
                    }
                    return;
                };
                let target = |name| Target::Member {
                    of: of.to_string(),
                    name,
                };
                let owner = Owner {
                    target: &target,
                    args: &ty.members,
                    name: of,
                };
                self.given(*body, Some(*body), given, &owner);
            }
            Value::Plain(_) | Value::Missing(_) => {}
        }
    }

    /// The names and values between the brackets `body`; what is missing is said at `at`.
    fn given(
        &mut self,
        at: Span,
        body: Option<Span>,
        given: &'a [(Span, Value)],
        owner: &Owner<'_>,
    ) {
        let names: Vec<String> = given
            .iter()
            .map(|(n, _)| n.of(self.text).to_string())
            .collect();
        let of = owner
            .args
            .iter()
            .map(|a| (a.name.clone(), a.shown.clone()))
            .collect();
        let given_names = names.clone();
        let place = body.map(|body| {
            (
                body,
                Place::Names {
                    of,
                    given: given_names,
                },
            )
        });
        self.found.places.extend(place);
        for (span, value) in given {
            let name = span.of(self.text);
            self.name(*span, (owner.target)(name.to_string()));
            let known = owner.args.iter().find(|arg| arg.name == name);
            let of = known.map_or("", |arg| arg.of.as_str());
            let end = match value {
                Value::Variable(span) | Value::Name(span) | Value::Plain(span) => span.end,
                Value::Object { body, .. } => body.start.saturating_sub(1),
                Value::Missing(at) => *at,
                Value::List { body, .. } => body.start.saturating_sub(1),
            };
            // Up to the next word: the value may not be begun.
            let rest = &self.text[end.max(span.end)..];
            let blank = rest.len() - rest.trim_start_matches([' ', '\t']).len();
            let whole = Span {
                start: span.end,
                end: end.max(span.end) + blank,
            };
            self.found
                .places
                .push((whole, Place::Value(of.to_string())));
            if known.is_none() && self.schema.is_known() {
                let params = json!({ "name": name, "of": owner.name });
                self.problem(*span, "error", "graphql.unknown-argument", params);
            }
            self.value(value, of);
        }
        let missing = owner
            .args
            .iter()
            .filter(|a| a.required && !names.contains(&a.name));
        let missing: Vec<&str> = missing.map(|a| a.name.as_str()).collect();
        if !missing.is_empty() {
            let params = json!({ "names": missing.join(", "), "of": owner.name });
            self.problem(at, "error", "graphql.missing-argument", params);
        }
    }

    fn args(&mut self, at: Span, args: &'a Args, owner: &Owner<'_>) {
        self.given(at, args.body, &args.given, owner);
    }

    fn directives(&mut self, applied: &'a [Applied]) {
        let schema = self.schema;
        for Applied { name: at, args } in applied {
            let name = at.of(self.text);
            self.name(*at, Target::Directive(name.to_string()));
            let known = schema.directives.get(name);
            if known.is_none() {
                if schema.is_known() && !name.is_empty() {
                    let params = json!({ "name": name });
                    self.problem(*at, "warning", "graphql.unknown-directive", params);
                }
                for (_, value) in &args.given {
                    self.value(value, "");
                }
                continue;
            }
            let target = |argument| Target::DirectiveArgument {
                directive: name.to_string(),
                name: argument,
            };
            let owner = Owner {
                target: &target,
                args: known.map_or(&[], |d| &d.args),
                name,
            };
            self.args(*at, args, &owner);
        }
    }

    fn selection(&mut self, selection: &'a Selection, of: Option<&'a Type>) {
        let name = of.map(|ty| ty.name.clone());
        // One that is missing has no place.
        if selection.body.start > 0 {
            self.found
                .places
                .push((selection.body, Place::Selection(name)));
        }
        for item in &selection.items {
            match item {
                Selected::Field {
                    name,
                    args,
                    directives,
                    selection,
                    ..
                } => {
                    self.field(*name, args, selection.as_ref(), of);
                    self.directives(directives);
                }
                Selected::Spread {
                    name: at,
                    directives,
                } => {
                    let name = at.of(self.text);
                    self.name(*at, Target::Fragment(name.to_string()));
                    self.spread.insert(name);
                    if !self.fragments.contains_key(name) {
                        let params = json!({ "name": name });
                        self.problem(*at, "error", "graphql.unknown-fragment", params);
                    }
                    self.directives(directives);
                }
                Selected::Inline {
                    on,
                    directives,
                    selection,
                } => {
                    let schema = self.schema;
                    let inner = match on {
                        Some(on) => {
                            self.type_name(*on);
                            schema.types.get(on.of(self.text))
                        }
                        None => of,
                    };
                    self.directives(directives);
                    self.selection(selection, inner);
                }
            }
        }
    }

    fn field(
        &mut self,
        at: Span,
        args: &'a Args,
        selection: Option<&'a Selection>,
        of: Option<&'a Type>,
    ) {
        let schema = self.schema;
        let name = at.of(self.text);
        let own = name.starts_with("__");
        let known = of.and_then(|ty| ty.member(name));
        let inner = known.and_then(|member| schema.types.get(&member.of));
        if let Some(ty) = of
            && !own
            && !name.is_empty()
        {
            let target = Target::Member {
                of: ty.name.clone(),
                name: name.to_string(),
            };
            self.name(at, target);
            match known {
                None => {
                    let params = json!({ "name": name, "type": ty.name });
                    self.problem(at, "error", "graphql.unknown-field", params);
                }
                Some(member) if member.deprecated => {
                    self.problem(at, "hint", "graphql.deprecated", json!({ "name": name }));
                }
                Some(_) => {}
            }
        }
        match known {
            Some(member) => {
                let type_name = of.map_or("", |ty| ty.name.as_str());
                let target = |argument| Target::Argument {
                    of: type_name.to_string(),
                    field: name.to_string(),
                    name: argument,
                };
                let owner = Owner {
                    target: &target,
                    args: &member.args,
                    name,
                };
                self.args(at, args, &owner);
            }
            None => {
                for (_, value) in &args.given {
                    self.value(value, "");
                }
            }
        }
        match (inner, selection) {
            (Some(ty), None) if ty.has_parts() => {
                let params = json!({ "name": name, "type": ty.name });
                self.problem(at, "error", "graphql.no-selection", params);
            }
            (Some(ty), Some(_)) if !ty.has_parts() => {
                let params = json!({ "name": name, "type": ty.name });
                self.problem(at, "error", "graphql.no-parts", params);
            }
            _ => {}
        }
        if let Some(selection) = selection {
            // Of what has no fields not each is said to be missing.
            self.selection(selection, inner.filter(|ty| ty.has_parts()));
        }
    }

    fn operation(&mut self, operation: &'a Operation) {
        let text = self.text;
        let declared = operation.variables.iter();
        self.variables = Some(declared.map(|v| (v.name.of(text), &v.ty)).collect());
        self.used.clear();
        self.spread.clear();
        if let Some(body) = operation.declared {
            self.found.places.push((body, Place::Variables));
        }
        for variable in &operation.variables {
            let target = Target::Variable {
                definition: self.definition,
                name: variable.name.of(text).to_string(),
            };
            self.name(variable.name, target);
            self.type_name(variable.ty.name);
            if let Some(default) = &variable.default {
                self.value(default, variable.ty.name.of(text));
            }
        }
        self.directives(&operation.directives);
        let kind = operation.kind.map_or("query", |kind| kind.of(text));
        let schema = self.schema;
        let root = schema.root(kind);
        if let Some(at) = operation.kind
            && root.is_none()
            && schema.is_known()
        {
            self.problem(at, "error", "graphql.no-root", json!({ "name": kind }));
        }
        self.selection(&operation.selection, root);
        // A fragment may use what is not used here.
        let mut seen = HashSet::new();
        let mut pending: Vec<String> = self.spread.iter().map(|s| (*s).to_string()).collect();
        let mut elsewhere = HashSet::new();
        let mut complete = true;
        while let Some(name) = pending.pop() {
            if !seen.insert(name.clone()) {
                continue;
            }
            let Some(shared) = self.fragments.get(&name) else {
                complete = false;
                continue;
            };
            let source = &shared.at.source;
            let defines =
                |d: &&Definition| matches!(d, Definition::Fragment(f) if f.name == shared.at.span);
            if let Some(Definition::Fragment(f)) = source.file.definitions.iter().find(defines) {
                gather(&source.text, &f.selection, &mut elsewhere, &mut pending);
            }
        }
        for variable in &operation.variables {
            let name = variable.name.of(text);
            if elsewhere.contains(name) {
                self.found.lent.insert(Target::Variable {
                    definition: self.definition,
                    name: name.to_string(),
                });
            }
            if complete && !self.used.contains(name) && !elsewhere.contains(name) {
                let params = json!({ "name": name });
                self.problem(variable.name, "warning", "graphql.unused-variable", params);
            }
        }
    }

    fn declared(&mut self, fields: &'a [Field], target: &dyn Fn(&str) -> Target) {
        let mut seen = HashSet::new();
        for field in fields {
            let name = field.name.of(self.text);
            self.name(field.name, target(name));
            if !seen.insert(name) {
                let params = json!({ "name": name });
                self.problem(field.name, "error", "graphql.same-name", params);
            }
            self.type_name(field.ty.name);
            if let Some(default) = &field.default {
                self.value(default, field.ty.name.of(self.text));
            }
            self.directives(&field.directives);
            let Target::Member { of, name } = target(name) else {
                continue;
            };
            let argument = |argument: &str| Target::Argument {
                of: of.clone(),
                field: name.clone(),
                name: argument.to_string(),
            };
            self.declared(&field.args, &argument);
        }
    }

    fn type_def(&mut self, def: &'a TypeDef) {
        let name = def.name.of(self.text);
        self.name(def.name, Target::Type(name.to_string()));
        if let Some(body) = def.body {
            self.found.places.push((body, Place::Declared(def.kind)));
        }
        self.directives(&def.directives);
        for &other in &def.others {
            self.type_name(other);
        }
        let target = |member: &str| Target::Member {
            of: name.to_string(),
            name: member.to_string(),
        };
        self.declared(&def.fields, &target);
        let schema = self.schema;
        let Some(ty) = schema.types.get(name).filter(|_| !def.extends) else {
            return;
        };
        for &other in &def.others {
            let Some(interface) = schema.types.get(other.of(self.text)) else {
                continue;
            };
            if interface.kind != Kind::Interface || def.kind == Kind::Union {
                continue;
            }
            let lacks = interface
                .members
                .iter()
                .filter(|m| ty.member(&m.name).is_none());
            let lacks: Vec<&str> = lacks.map(|m| m.name.as_str()).collect();
            if !lacks.is_empty() {
                let params = json!({ "names": lacks.join(", "), "type": interface.name });
                self.problem(other, "error", "graphql.missing-field", params);
            }
        }
    }
}

/// The variables `selection` uses, and the fragments it spreads.
fn gather(text: &str, selection: &Selection, used: &mut HashSet<String>, spread: &mut Vec<String>) {
    fn value(text: &str, given: &Value, used: &mut HashSet<String>) {
        match given {
            Value::Variable(name) => {
                used.insert(name.of(text).to_string());
            }
            Value::List { items, .. } => items.iter().for_each(|item| value(text, item, used)),
            Value::Object { given, .. } => given.iter().for_each(|(_, v)| value(text, v, used)),
            _ => {}
        }
    }
    let args = |args: &Args, used: &mut HashSet<String>| {
        args.given.iter().for_each(|(_, v)| value(text, v, used));
    };
    for item in &selection.items {
        let (directives, inner) = match item {
            Selected::Field {
                args: given,
                directives,
                selection,
                ..
            } => {
                args(given, used);
                (directives, selection.as_ref())
            }
            Selected::Spread { name, directives } => {
                spread.push(name.of(text).to_string());
                (directives, None)
            }
            Selected::Inline {
                directives,
                selection,
                ..
            } => (directives, Some(selection)),
        };
        for directive in directives {
            args(&directive.args, used);
        }
        if let Some(inner) = inner {
            gather(text, inner, used, spread);
        }
    }
}

/// Looks at `file`, read from `text`.
pub fn walk(
    text: &str,
    file: &File,
    schema: &Schema,
    fragments: &HashMap<String, Shared>,
) -> Found {
    let mut walk = Walk {
        text,
        schema,
        fragments,
        definition: 0,
        variables: None,
        used: HashSet::new(),
        spread: HashSet::new(),
        found: Found::default(),
    };
    for mistake in &file.mistakes {
        let params = json!({ "name": mistake.name });
        walk.problem(mistake.span, "error", mistake.key, params);
    }
    let mut seen = HashSet::new();
    for (index, definition) in file.definitions.iter().enumerate() {
        walk.definition = index;
        walk.variables = None;
        let mut once = None;
        match definition {
            Definition::Type(def) => {
                once = (!def.extends).then_some(("type", def.name));
                walk.type_def(def);
            }
            Definition::Directive(def) => {
                once = Some(("directive", def.name));
                let name = def.name.of(text);
                walk.name(def.name, Target::Directive(name.to_string()));
                let argument = |argument: &str| Target::DirectiveArgument {
                    directive: name.to_string(),
                    name: argument.to_string(),
                };
                walk.declared(&def.args, &argument);
            }
            Definition::Schema { roots, .. } => {
                for (_, ty) in roots {
                    walk.type_name(*ty);
                }
            }
            Definition::Operation(operation) => {
                once = operation.name.map(|name| ("operation", name));
                walk.operation(operation);
            }
            Definition::Fragment(fragment) => {
                once = Some(("fragment", fragment.name));
                let name = fragment.name.of(text).to_string();
                walk.name(fragment.name, Target::Fragment(name));
                walk.type_name(fragment.on);
                walk.directives(&fragment.directives);
                let on = schema.types.get(fragment.on.of(text));
                walk.selection(&fragment.selection, on);
            }
        }
        if let Some((what, name)) = once
            && !seen.insert((what, name.of(text)))
        {
            let params = json!({ "name": name.of(text) });
            walk.problem(name, "error", "graphql.same-name", params);
        }
    }
    let mut found = walk.found;
    found.problems.sort_by_key(|p| (p.start, p.end));
    found.names.sort_by_key(|(span, _)| *span);
    found
}

#[cfg(test)]
#[path = "walk_test.rs"]
mod tests;
