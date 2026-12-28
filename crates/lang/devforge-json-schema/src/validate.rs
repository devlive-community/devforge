//! Checking an instance against a schema.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};

use regex::Regex;
use serde_json::{Map, Value};

use crate::instance::{Instance, Kind, Property, Span, number_value};
use crate::set::SchemaSet;
use crate::url::{resolve, split_fragment};

/// How much checking one validation may do, so that a document and a schema that multiply
/// (many `anyOf` levels over a large file) cannot hold the editor up.
const MAX_STEPS: usize = 400_000;
/// How many references may be followed for one value: a schema that only refers to itself
/// would otherwise go round forever.
const MAX_REFS: usize = 32;
/// How many accepted values a message lists.
const MAX_LISTED: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Warning,
    /// What still works but is on its way out (`deprecated`).
    Info,
}

/// What is wrong, where: `key` a message of the plugin, `params` what fills it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub span: Span,
    pub severity: Severity,
    pub key: &'static str,
    pub params: Vec<(&'static str, String)>,
}

/// What a validation found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub problems: Vec<Problem>,
    /// Documents the schema refers to that the set does not hold, without fragments.
    pub missing: Vec<String>,
}

/// Checks `instance` against the schema `url` names in `set`. A schema the set does not
/// hold checks nothing and is listed as missing.
pub fn validate(set: &SchemaSet, url: &str, instance: &Instance) -> Outcome {
    let validator = Validator {
        set,
        steps: Cell::new(0),
        missing: RefCell::default(),
        patterns: RefCell::default(),
        entered: RefCell::default(),
    };
    let mut problems = Vec::new();
    match set.lookup(url) {
        Some((schema, base)) => validator.check(schema, &base, instance, 0, &mut problems),
        None => validator.missed(url),
    }
    problems.sort_by(|a, b| (a.span, a.key).cmp(&(b.span, b.key)));
    problems.dedup();
    Outcome {
        problems,
        missing: validator.missing.into_inner().into_iter().collect(),
    }
}

struct Validator<'a> {
    set: &'a SchemaSet,
    steps: Cell<usize>,
    missing: RefCell<BTreeSet<String>>,
    /// Compiled patterns; `None` for one Rust's regular expressions cannot read.
    patterns: RefCell<HashMap<String, Option<Regex>>>,
    /// The references being followed, each with the value it is followed for (by address):
    /// meeting one again for the same value is a cycle, which checks nothing new.
    entered: RefCell<Vec<(usize, usize)>>,
}

fn problem(span: Span, key: &'static str, params: Vec<(&'static str, String)>) -> Problem {
    Problem {
        span,
        severity: Severity::Warning,
        key,
        params,
    }
}

/// Whether the instance is of the JSON type `name`.
fn is_type(instance: &Instance, name: &str) -> bool {
    match (name, &instance.kind) {
        ("null", Kind::Null) | ("boolean", Kind::Bool(_)) | ("number", Kind::Number(_)) => true,
        ("integer", Kind::Number(n)) => n.fract() == 0.0,
        ("string", Kind::String(_)) | ("array", Kind::Array(_)) | ("object", Kind::Object(_)) => {
            true
        }
        _ => false,
    }
}

/// The type names of a schema's `type`.
fn types(map: &Map<String, Value>) -> Option<Vec<&str>> {
    match map.get("type")? {
        Value::String(name) => Some(vec![name.as_str()]),
        Value::Array(names) => Some(names.iter().filter_map(Value::as_str).collect()),
        _ => None,
    }
}

/// JSON equality, numbers compared by value (`1` equals `1.0`).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

fn shown(value: &Value) -> String {
    let text = value.to_string();
    if text.chars().count() > 60 {
        format!("{}…", text.chars().take(60).collect::<String>())
    } else {
        text
    }
}

fn limit(value: &Value) -> String {
    match value.as_f64() {
        Some(n) => number_value(n).to_string(),
        None => value.to_string(),
    }
}

impl<'a> Validator<'a> {
    fn missed(&self, url: &str) {
        let (document, _) = split_fragment(url);
        if !self.set.knows(document) {
            self.missing.borrow_mut().insert(document.to_string());
        }
    }

    fn pattern(&self, source: &str) -> Option<Regex> {
        self.patterns
            .borrow_mut()
            .entry(source.to_string())
            .or_insert_with(|| Regex::new(source).ok())
            .clone()
    }

    /// The problems `schema` finds in `instance`, kept apart (for `anyOf`, `not`…).
    fn trial(
        &self,
        schema: &'a Value,
        base: &str,
        instance: &Instance,
        refs: usize,
    ) -> Vec<Problem> {
        let mut out = Vec::new();
        self.check(schema, base, instance, refs, &mut out);
        out
    }

    fn check(
        &self,
        schema: &'a Value,
        base: &str,
        instance: &Instance,
        refs: usize,
        out: &mut Vec<Problem>,
    ) {
        if self.steps.get() >= MAX_STEPS || matches!(instance.kind, Kind::Invalid) {
            return;
        }
        self.steps.set(self.steps.get() + 1);
        let map = match schema {
            Value::Object(map) => map,
            Value::Bool(false) => {
                out.push(problem(instance.mark, "json.schema.false", Vec::new()));
                return;
            }
            _ => return,
        };
        let own_base;
        let base = match map
            .get("$id")
            .or_else(|| map.get("id"))
            .and_then(Value::as_str)
        {
            Some(id) if !id.starts_with('#') => {
                own_base = split_fragment(&resolve(base, id)).0.to_string();
                own_base.as_str()
            }
            _ => base,
        };
        let mut local = Vec::new();
        self.keywords(map, base, instance, refs, &mut local);
        if let Some(message) = map.get("errorMessage").and_then(Value::as_str)
            && local
                .iter()
                .any(|p| p.span == instance.mark || p.span == instance.span)
        {
            local.retain(|p| p.span != instance.mark && p.span != instance.span);
            local.push(problem(
                instance.mark,
                "json.schema.custom",
                vec![("message", message.to_string())],
            ));
        }
        out.append(&mut local);
    }

    fn keywords(
        &self,
        map: &'a Map<String, Value>,
        base: &str,
        instance: &Instance,
        refs: usize,
        out: &mut Vec<Problem>,
    ) {
        if let Some(reference) = map.get("$ref").and_then(Value::as_str) {
            let target = resolve(base, reference);
            if refs < MAX_REFS {
                match self.set.lookup(&target) {
                    Some((schema, target_base)) => {
                        let entry = (
                            std::ptr::from_ref(schema) as usize,
                            std::ptr::from_ref(instance) as usize,
                        );
                        if !self.entered.borrow().contains(&entry) {
                            self.entered.borrow_mut().push(entry);
                            self.check(schema, &target_base, instance, refs + 1, out);
                            self.entered.borrow_mut().pop();
                        }
                    }
                    None => self.missed(&target),
                }
            }
        }
        self.deprecation(map, instance, out);
        if let Some(names) = types(map)
            && !names.is_empty()
            && !names.iter().any(|name| is_type(instance, name))
        {
            out.push(problem(
                instance.mark,
                "json.schema.type",
                vec![("expected", names.join(" | "))],
            ));
            // The other keywords would only say the same again.
            return;
        }
        let value = instance.to_value();
        if let Some(Value::Array(accepted)) = map.get("enum")
            && !accepted.iter().any(|v| same(v, &value))
        {
            let mut listed: Vec<String> = accepted.iter().take(MAX_LISTED).map(shown).collect();
            if accepted.len() > MAX_LISTED {
                listed.push("…".to_string());
            }
            out.push(problem(
                instance.mark,
                "json.schema.enum",
                vec![("values", listed.join(", "))],
            ));
        }
        if let Some(expected) = map.get("const")
            && !same(expected, &value)
        {
            out.push(problem(
                instance.mark,
                "json.schema.const",
                vec![("value", shown(expected))],
            ));
        }
        match &instance.kind {
            Kind::Number(n) => self.number(map, *n, instance, out),
            Kind::String(text) => self.string(map, text, instance, out),
            Kind::Array(items) => self.array(map, base, items, instance, refs, out),
            Kind::Object(properties) => self.object(map, base, properties, instance, refs, out),
            _ => {}
        }
        self.combinators(map, base, instance, refs, out);
        if let (Some(schema), Kind::Object(properties)) =
            (map.get("unevaluatedProperties"), &instance.kind)
            && schema != &Value::Bool(true)
        {
            self.unevaluated(map, schema, base, instance, properties, refs, out);
        }
    }

    /// `unevaluatedProperties`: like `additionalProperties`, but knowing also what the schemas
    /// this one is made of say.
    #[allow(clippy::too_many_arguments)]
    fn unevaluated(
        &self,
        map: &'a Map<String, Value>,
        schema: &'a Value,
        base: &str,
        instance: &Instance,
        properties: &[Property],
        refs: usize,
        out: &mut Vec<Problem>,
    ) {
        let mut known = BTreeSet::new();
        if !self.evaluated(map, base, instance, properties, refs, &mut known) {
            return;
        }
        for property in properties {
            if known.contains(&property.key) {
                continue;
            }
            if schema == &Value::Bool(false) {
                out.push(problem(
                    property.key_span,
                    "json.schema.property-not-allowed",
                    vec![("name", property.key.clone())],
                ));
            } else {
                self.check(schema, base, &property.value, refs, out);
            }
        }
    }

    /// Adds the properties `map` says something of to `known`. Whether that is all it says:
    /// not when it takes any other property, or refers to a schema that is not there.
    fn evaluated(
        &self,
        map: &'a Map<String, Value>,
        base: &str,
        instance: &Instance,
        properties: &[Property],
        refs: usize,
        known: &mut BTreeSet<String>,
    ) -> bool {
        if map.contains_key("additionalProperties") || refs >= MAX_REFS {
            return false;
        }
        let declared = map.get("properties").and_then(Value::as_object);
        known.extend(declared.into_iter().flat_map(|d| d.keys().cloned()));
        let patterns = map.get("patternProperties").and_then(Value::as_object);
        for source in patterns.into_iter().flat_map(Map::keys) {
            let Some(pattern) = self.pattern(source) else {
                return false;
            };
            let taken = properties.iter().filter(|p| pattern.is_match(&p.key));
            known.extend(taken.map(|p| p.key.clone()));
        }
        // What applies to the same value, with the base its references are resolved by.
        let mut parts: Vec<(&'a Value, String, usize)> = Vec::new();
        if let Some(reference) = map.get("$ref").and_then(Value::as_str) {
            let Some((schema, base)) = self.set.lookup(&resolve(base, reference)) else {
                return false;
            };
            parts.push((schema, base, refs + 1));
        }
        let accepts = |schema: &'a Value| self.trial(schema, base, instance, refs).is_empty();
        let mut here: Vec<&'a Value> = Vec::new();
        let list = |key: &str| map.get(key).and_then(Value::as_array).into_iter().flatten();
        here.extend(list("allOf"));
        here.extend(list("anyOf").chain(list("oneOf")).filter(|s| accepts(s)));
        if let Some(condition) = map.get("if") {
            if accepts(condition) {
                here.push(condition);
                here.extend(map.get("then"));
            } else {
                here.extend(map.get("else"));
            }
        }
        let dependent = map.get("dependentSchemas").and_then(Value::as_object);
        for (name, schema) in dependent.into_iter().flatten() {
            if properties.iter().any(|p| p.key == *name) {
                here.push(schema);
            }
        }
        parts.extend(here.into_iter().map(|s| (s, base.to_string(), refs)));
        parts.into_iter().all(|(schema, base, refs)| {
            schema.as_object().is_none_or(|part| {
                !part.contains_key("unevaluatedProperties")
                    && self.evaluated(part, &base, instance, properties, refs, known)
            })
        })
    }

    fn deprecation(&self, map: &Map<String, Value>, instance: &Instance, out: &mut Vec<Problem>) {
        let message = map.get("deprecationMessage").and_then(Value::as_str);
        let deprecated = map.get("deprecated").and_then(Value::as_bool) == Some(true);
        let (key, params) = match (message, deprecated) {
            (Some(message), _) => (
                "json.schema.deprecated-message",
                vec![("message", message.to_string())],
            ),
            (None, true) => ("json.schema.deprecated", Vec::new()),
            (None, false) => return,
        };
        out.push(Problem {
            span: instance.mark,
            severity: Severity::Info,
            key,
            params,
        });
    }

    fn number(
        &self,
        map: &Map<String, Value>,
        n: f64,
        instance: &Instance,
        out: &mut Vec<Problem>,
    ) {
        let get = |key: &str| map.get(key).and_then(Value::as_f64);
        // Draft 4 writes exclusive limits as booleans beside `minimum` and `maximum`.
        let exclusive = |key: &str| map.get(key).and_then(Value::as_bool) == Some(true);
        let mut push = |key: &'static str, bound: &Value| {
            out.push(problem(instance.mark, key, vec![("limit", limit(bound))]));
        };
        if let Some(min) = get("minimum") {
            if exclusive("exclusiveMinimum") && n <= min {
                push("json.schema.exclusive-minimum", &map["minimum"]);
            } else if n < min {
                push("json.schema.minimum", &map["minimum"]);
            }
        }
        if let Some(max) = get("maximum") {
            if exclusive("exclusiveMaximum") && n >= max {
                push("json.schema.exclusive-maximum", &map["maximum"]);
            } else if n > max {
                push("json.schema.maximum", &map["maximum"]);
            }
        }
        if let Some(min) = get("exclusiveMinimum")
            && n <= min
        {
            push("json.schema.exclusive-minimum", &map["exclusiveMinimum"]);
        }
        if let Some(max) = get("exclusiveMaximum")
            && n >= max
        {
            push("json.schema.exclusive-maximum", &map["exclusiveMaximum"]);
        }
        if let Some(step) = get("multipleOf")
            && step > 0.0
        {
            let quotient = n / step;
            if (quotient - quotient.round()).abs() > 1e-9 * quotient.abs().max(1.0) {
                push("json.schema.multiple-of", &map["multipleOf"]);
            }
        }
    }

    fn string(
        &self,
        map: &Map<String, Value>,
        text: &str,
        instance: &Instance,
        out: &mut Vec<Problem>,
    ) {
        let length = text.chars().count() as f64;
        if let Some(min) = map.get("minLength").and_then(Value::as_f64)
            && length < min
        {
            out.push(problem(
                instance.mark,
                "json.schema.min-length",
                vec![("limit", limit(&map["minLength"]))],
            ));
        }
        if let Some(max) = map.get("maxLength").and_then(Value::as_f64)
            && length > max
        {
            out.push(problem(
                instance.mark,
                "json.schema.max-length",
                vec![("limit", limit(&map["maxLength"]))],
            ));
        }
        if let Some(source) = map.get("pattern").and_then(Value::as_str)
            && let Some(pattern) = self.pattern(source)
            && !pattern.is_match(text)
        {
            out.push(
                match map.get("patternErrorMessage").and_then(Value::as_str) {
                    Some(message) => problem(
                        instance.mark,
                        "json.schema.custom",
                        vec![("message", message.to_string())],
                    ),
                    None => problem(
                        instance.mark,
                        "json.schema.pattern",
                        vec![("pattern", source.to_string())],
                    ),
                },
            );
        }
    }

    fn array(
        &self,
        map: &'a Map<String, Value>,
        base: &str,
        items: &[Instance],
        instance: &Instance,
        refs: usize,
        out: &mut Vec<Problem>,
    ) {
        let count = items.len() as f64;
        if let Some(min) = map.get("minItems").and_then(Value::as_f64)
            && count < min
        {
            out.push(problem(
                instance.mark,
                "json.schema.min-items",
                vec![("limit", limit(&map["minItems"]))],
            ));
        }
        if let Some(max) = map.get("maxItems").and_then(Value::as_f64)
            && count > max
        {
            out.push(problem(
                instance.mark,
                "json.schema.max-items",
                vec![("limit", limit(&map["maxItems"]))],
            ));
        }
        if map.get("uniqueItems").and_then(Value::as_bool) == Some(true) {
            let values: Vec<Value> = items.iter().map(Instance::to_value).collect();
            for (i, value) in values.iter().enumerate() {
                if values[..i].iter().any(|earlier| same(earlier, value)) {
                    out.push(problem(
                        items[i].mark,
                        "json.schema.unique-items",
                        Vec::new(),
                    ));
                }
            }
        }
        // Items checked by position, and the schema for the rest.
        let (positional, rest): (&[Value], Option<&Value>) =
            match (map.get("prefixItems"), map.get("items")) {
                (Some(Value::Array(prefix)), items) => (prefix, items),
                (_, Some(Value::Array(tuple))) => (tuple, map.get("additionalItems")),
                (_, items) => (&[], items),
            };
        for (i, item) in items.iter().enumerate() {
            match positional.get(i) {
                Some(schema) => self.check(schema, base, item, refs, out),
                None => match rest {
                    Some(Value::Bool(false)) => out.push(problem(
                        item.mark,
                        "json.schema.additional-items",
                        vec![("limit", positional.len().to_string())],
                    )),
                    Some(schema) => self.check(schema, base, item, refs, out),
                    None => {}
                },
            }
        }
        if let Some(contains) = map.get("contains") {
            let matching = items
                .iter()
                .filter(|item| self.trial(contains, base, item, refs).is_empty())
                .count() as f64;
            let min = map
                .get("minContains")
                .and_then(Value::as_f64)
                .unwrap_or(1.0);
            if matching < min {
                out.push(problem(instance.mark, "json.schema.contains", Vec::new()));
            }
            if let Some(max) = map.get("maxContains").and_then(Value::as_f64)
                && matching > max
            {
                out.push(problem(
                    instance.mark,
                    "json.schema.max-contains",
                    vec![("limit", limit(&map["maxContains"]))],
                ));
            }
        }
    }

    fn object(
        &self,
        map: &'a Map<String, Value>,
        base: &str,
        properties: &[crate::Property],
        instance: &Instance,
        refs: usize,
        out: &mut Vec<Problem>,
    ) {
        let count = properties.len() as f64;
        if let Some(min) = map.get("minProperties").and_then(Value::as_f64)
            && count < min
        {
            out.push(problem(
                instance.mark,
                "json.schema.min-properties",
                vec![("limit", limit(&map["minProperties"]))],
            ));
        }
        if let Some(max) = map.get("maxProperties").and_then(Value::as_f64)
            && count > max
        {
            out.push(problem(
                instance.mark,
                "json.schema.max-properties",
                vec![("limit", limit(&map["maxProperties"]))],
            ));
        }
        let has = |name: &str| properties.iter().any(|p| p.key == name);
        if let Some(Value::Array(required)) = map.get("required") {
            for name in required.iter().filter_map(Value::as_str) {
                if !has(name) {
                    out.push(problem(
                        instance.mark,
                        "json.schema.required",
                        vec![("name", name.to_string())],
                    ));
                }
            }
        }
        let declared = map.get("properties").and_then(Value::as_object);
        let patterns: Vec<(Regex, &Value)> = map
            .get("patternProperties")
            .and_then(Value::as_object)
            .map(|patterns| {
                patterns
                    .iter()
                    .filter_map(|(source, schema)| Some((self.pattern(source)?, schema)))
                    .collect()
            })
            .unwrap_or_default();
        let additional = map.get("additionalProperties");
        let names = map.get("propertyNames");
        for property in properties {
            let mut matched = false;
            if let Some(schema) = declared.and_then(|d| d.get(&property.key)) {
                matched = true;
                if schema == &Value::Bool(false) {
                    out.push(problem(
                        property.key_span,
                        "json.schema.property-not-allowed",
                        vec![("name", property.key.clone())],
                    ));
                } else {
                    self.check(schema, base, &property.value, refs, out);
                }
            }
            for (pattern, schema) in &patterns {
                if pattern.is_match(&property.key) {
                    matched = true;
                    self.check(schema, base, &property.value, refs, out);
                }
            }
            if !matched {
                match additional {
                    Some(Value::Bool(false)) => out.push(problem(
                        property.key_span,
                        "json.schema.property-not-allowed",
                        vec![("name", property.key.clone())],
                    )),
                    Some(schema) => self.check(schema, base, &property.value, refs, out),
                    None => {}
                }
            }
            if let Some(schema) = names {
                let key = Instance {
                    span: property.key_span,
                    mark: property.key_span,
                    kind: Kind::String(property.key.clone()),
                };
                self.check(schema, base, &key, refs, out);
            }
        }
        let dependencies = ["dependencies", "dependentRequired", "dependentSchemas"]
            .iter()
            .filter_map(|key| map.get(*key).and_then(Value::as_object));
        for dependencies in dependencies {
            for (name, dependency) in dependencies {
                if !has(name) {
                    continue;
                }
                match dependency {
                    Value::Array(needed) => {
                        for needed in needed.iter().filter_map(Value::as_str) {
                            if !has(needed) {
                                out.push(problem(
                                    instance.mark,
                                    "json.schema.dependency",
                                    vec![("name", name.clone()), ("needs", needed.to_string())],
                                ));
                            }
                        }
                    }
                    schema => self.check(schema, base, instance, refs, out),
                }
            }
        }
    }

    fn combinators(
        &self,
        map: &'a Map<String, Value>,
        base: &str,
        instance: &Instance,
        refs: usize,
        out: &mut Vec<Problem>,
    ) {
        if let Some(Value::Array(all)) = map.get("allOf") {
            for schema in all {
                self.check(schema, base, instance, refs, out);
            }
        }
        if let Some(Value::Array(any)) = map.get("anyOf") {
            self.alternatives(any, base, instance, refs, false, out);
        }
        if let Some(Value::Array(one)) = map.get("oneOf") {
            self.alternatives(one, base, instance, refs, true, out);
        }
        if let Some(not) = map.get("not")
            && self.trial(not, base, instance, refs).is_empty()
        {
            out.push(problem(instance.mark, "json.schema.not", Vec::new()));
        }
        if let Some(condition) = map.get("if") {
            let branch = if self.trial(condition, base, instance, refs).is_empty() {
                map.get("then")
            } else {
                map.get("else")
            };
            if let Some(schema) = branch {
                self.check(schema, base, instance, refs, out);
            }
        }
    }

    /// `anyOf` (or `oneOf` when `exactly_one`): when no branch accepts the value, the problems
    /// of the branch that comes closest; a value of a type no branch takes is one problem.
    fn alternatives(
        &self,
        branches: &'a [Value],
        base: &str,
        instance: &Instance,
        refs: usize,
        exactly_one: bool,
        out: &mut Vec<Problem>,
    ) {
        let mut best: Option<Vec<Problem>> = None;
        let mut accepted = 0;
        let mut expected: Vec<String> = Vec::new();
        for branch in branches {
            let problems = self.trial(branch, base, instance, refs);
            if problems.is_empty() {
                accepted += 1;
                if !exactly_one {
                    return;
                }
                continue;
            }
            match self.branch_types(branch, base, refs) {
                Some(names) if !names.iter().any(|n| is_type(instance, n)) => {
                    for name in names {
                        if !expected.contains(&name) {
                            expected.push(name);
                        }
                    }
                }
                _ => {
                    if best.as_ref().is_none_or(|b| problems.len() < b.len()) {
                        best = Some(problems);
                    }
                }
            }
        }
        if accepted > 1 && exactly_one {
            out.push(problem(instance.mark, "json.schema.one-of", Vec::new()));
        }
        if accepted > 0 {
            return;
        }
        match best {
            Some(mut problems) => out.append(&mut problems),
            None if !expected.is_empty() => out.push(problem(
                instance.mark,
                "json.schema.type",
                vec![("expected", expected.join(" | "))],
            )),
            None => out.push(problem(instance.mark, "json.schema.no-match", Vec::new())),
        }
    }

    /// The types a branch takes, following its references; `None` when it does not say.
    fn branch_types(&self, schema: &'a Value, base: &str, refs: usize) -> Option<Vec<String>> {
        let map = schema.as_object()?;
        if let Some(names) = types(map) {
            return Some(names.into_iter().map(str::to_string).collect());
        }
        let reference = map.get("$ref").and_then(Value::as_str)?;
        if refs >= MAX_REFS {
            return None;
        }
        let (target, target_base) = self.set.lookup(&resolve(base, reference))?;
        self.branch_types(target, &target_base, refs + 1)
    }
}

#[cfg(test)]
#[path = "validate_test.rs"]
mod tests;
