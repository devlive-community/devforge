//! What a schema says about a place in a document: the properties and values that can stand
//! there, and what they are for.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use regex::Regex;
use serde_json::{Map, Value};

use crate::set::SchemaSet;
use crate::url::{resolve, split_fragment};

/// How many schemas one place may lead to.
const MOST: usize = 2_000;

/// A step from a value to one in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Key(String),
    Item(usize),
}

/// What is known of a value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub title: Option<String>,
    pub description: Option<String>,
    /// The JSON types it can have, as the schemas name them.
    pub types: Vec<String>,
    pub default: Option<Value>,
    /// The only values it can have, when they are listed, with what each means.
    pub values: Vec<(Value, Option<String>)>,
    pub deprecated: bool,
}

/// A property an object can have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub required: bool,
    pub about: About,
}

/// Answers from the schema `url` names in a set. References to documents the set does not hold
/// are gathered in [`Guide::missing`].
#[derive(Debug)]
pub struct Guide<'a> {
    set: &'a SchemaSet,
    url: &'a str,
    missing: RefCell<BTreeSet<String>>,
}

type Found<'a> = Vec<(&'a Map<String, Value>, String)>;

impl<'a> Guide<'a> {
    pub fn new(set: &'a SchemaSet, url: &'a str) -> Self {
        Self {
            set,
            url,
            missing: RefCell::default(),
        }
    }

    /// Documents that were referred to and are not there, without fragments.
    pub fn missing(&self) -> Vec<String> {
        self.missing.borrow().iter().cloned().collect()
    }

    fn look(&self, url: &str) -> Option<(&'a Value, String)> {
        let found = self.set.lookup(url);
        if found.is_none() {
            let (document, _) = split_fragment(url);
            if !self.set.knows(document) {
                self.missing.borrow_mut().insert(document.to_string());
            }
        }
        found
    }

    /// `schema` with all it refers to and offers as an alternative.
    fn spread(
        &self,
        schema: &'a Value,
        base: &str,
        seen: &mut HashSet<usize>,
        out: &mut Found<'a>,
    ) {
        let Value::Object(map) = schema else { return };
        if out.len() >= MOST || !seen.insert(std::ptr::from_ref(schema) as usize) {
            return;
        }
        let id = map
            .get("$id")
            .or_else(|| map.get("id"))
            .and_then(Value::as_str);
        let base = match id {
            Some(id) if !id.starts_with('#') => split_fragment(&resolve(base, id)).0.to_string(),
            _ => base.to_string(),
        };
        out.push((map, base.clone()));
        if let Some(reference) = map.get("$ref").and_then(Value::as_str)
            && let Some((target, base)) = self.look(&resolve(&base, reference))
        {
            self.spread(target, &base, seen, out);
        }
        for key in ["allOf", "anyOf", "oneOf"] {
            for branch in map.get(key).and_then(Value::as_array).into_iter().flatten() {
                self.spread(branch, &base, seen, out);
            }
        }
        for key in ["then", "else"] {
            if let Some(branch) = map.get(key) {
                self.spread(branch, &base, seen, out);
            }
        }
    }

    /// The schemas for the value at `path`.
    fn at(&self, path: &[Step]) -> Found<'a> {
        let mut found = Vec::new();
        if let Some((root, base)) = self.look(self.url) {
            self.spread(root, &base, &mut HashSet::new(), &mut found);
        }
        for step in path {
            let mut seen = HashSet::new();
            let mut next = Vec::new();
            for (map, base) in &found {
                for schema in inside(map, step) {
                    self.spread(schema, base, &mut seen, &mut next);
                }
            }
            found = next;
        }
        found
    }

    /// The properties the object at `path` can have, by name.
    pub fn members(&self, path: &[Step]) -> Vec<Member> {
        let mut members: BTreeMap<&str, Member> = BTreeMap::new();
        let found = self.at(path);
        for (map, base) in &found {
            for (name, schema) in map
                .get("properties")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
            {
                // `false` takes a property away that another schema allows.
                if schema == &Value::Bool(false) {
                    continue;
                }
                let mut parts = Vec::new();
                self.spread(schema, base, &mut HashSet::new(), &mut parts);
                let about = about(&parts);
                members
                    .entry(name)
                    .and_modify(|known| known.about.join(about.clone()))
                    .or_insert_with(|| Member {
                        name: name.clone(),
                        required: false,
                        about,
                    });
            }
        }
        for (map, _) in &found {
            let required = map
                .get("required")
                .and_then(Value::as_array)
                .into_iter()
                .flatten();
            for name in required.filter_map(Value::as_str) {
                if let Some(member) = members.get_mut(name) {
                    member.required = true;
                }
            }
        }
        members.into_values().collect()
    }

    /// What is known of the value at `path`; nothing where no schema says anything of it.
    pub fn about(&self, path: &[Step]) -> Option<About> {
        let found = self.at(path);
        (!found.is_empty()).then(|| about(&found))
    }
}

/// What `map` says of the value `step` leads to.
fn inside<'a>(map: &'a Map<String, Value>, step: &Step) -> Vec<&'a Value> {
    match step {
        Step::Key(name) => {
            let own = map.get("properties").and_then(|p| p.get(name));
            let patterns = map.get("patternProperties").and_then(Value::as_object);
            let matching = patterns.into_iter().flatten().filter(|(pattern, _)| {
                Regex::new(pattern).is_ok_and(|pattern| pattern.is_match(name))
            });
            let mut found: Vec<&Value> = own.into_iter().chain(matching.map(|(_, s)| s)).collect();
            if found.is_empty() {
                found.extend(map.get("additionalProperties"));
            }
            found
        }
        Step::Item(index) => {
            let first = ["prefixItems", "items"]
                .iter()
                .find_map(|key| map.get(*key)?.as_array()?.get(*index));
            let rest = || {
                ["items", "additionalItems"]
                    .iter()
                    .filter_map(|key| map.get(*key))
                    .find(|schema| schema.is_object())
            };
            first.or_else(rest).into_iter().collect()
        }
    }
}

fn text(map: &Map<String, Value>, key: &str) -> Option<String> {
    let text = map.get(key)?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// What `parts` together say of one value: the first text there is, and all types and values.
fn about(parts: &Found<'_>) -> About {
    let mut whole = About::default();
    for (map, _) in parts {
        whole.join(About {
            title: text(map, "title"),
            description: text(map, "description").or_else(|| text(map, "markdownDescription")),
            types: match map.get("type") {
                Some(Value::String(one)) => vec![one.clone()],
                Some(Value::Array(many)) => many
                    .iter()
                    .filter_map(|t| Some(t.as_str()?.to_string()))
                    .collect(),
                _ => Vec::new(),
            },
            default: map.get("default").cloned(),
            values: values(map),
            deprecated: map.get("deprecated") == Some(&Value::Bool(true))
                || map.contains_key("deprecationMessage"),
        });
    }
    whole
}

/// The values `map` lists.
fn values(map: &Map<String, Value>) -> Vec<(Value, Option<String>)> {
    if let Some(only) = map.get("const") {
        return vec![(only.clone(), text(map, "description"))];
    }
    let listed = map.get("enum").and_then(Value::as_array);
    let told = ["enumDescriptions", "markdownEnumDescriptions"]
        .iter()
        .find_map(|key| map.get(*key)?.as_array());
    let told = |at: usize| Some(told?.get(at)?.as_str()?.to_string());
    let listed = listed.into_iter().flatten().enumerate();
    listed
        .map(|(at, value)| (value.clone(), told(at)))
        .collect()
}

impl About {
    fn join(&mut self, other: Self) {
        self.title = self.title.take().or(other.title);
        self.description = self.description.take().or(other.description);
        self.default = self.default.take().or(other.default);
        self.deprecated |= other.deprecated;
        for name in other.types {
            if !self.types.contains(&name) {
                self.types.push(name);
            }
        }
        for (value, told) in other.values {
            if !self.values.iter().any(|(known, _)| *known == value) {
                self.values.push((value, told));
            }
        }
    }
}

#[cfg(test)]
#[path = "guide_test.rs"]
mod tests;
