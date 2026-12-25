//! Classes that hold a piece of JSON: Java classes, records or Lombok classes in one file, or
//! TypeScript interfaces. The objects of a list make one class with the fields of all of them.

use std::collections::BTreeSet;

use devforge_base::{Error, Result};
use serde::Deserialize;

use crate::json::{Json, Width};
use crate::words::{camel, pascal};

/// What to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    /// A Java class with getters and setters.
    Java,
    Record,
    /// A Java class with Lombok's `@Data`.
    Lombok,
    TypeScript,
}

/// What values of one place are.
#[derive(Debug, Clone, PartialEq)]
enum Shape {
    /// Only null or nothing was there.
    Unknown,
    Bool,
    Int(Width),
    Float,
    Text,
    List(Box<Type>),
    Object(Vec<Field>),
    /// Values that have nothing in common.
    Any,
}

#[derive(Debug, Clone, PartialEq)]
struct Type {
    shape: Shape,
    null: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Field {
    key: String,
    of: Type,
    /// Not every object has it.
    missing: bool,
}

fn type_of(json: &Json) -> Type {
    let shape = match json {
        Json::Null => Shape::Unknown,
        Json::Bool => Shape::Bool,
        Json::Int(width) => Shape::Int(*width),
        Json::Float => Shape::Float,
        Json::Text => Shape::Text,
        Json::List(items) => {
            let all = items.iter().map(type_of).reduce(merged);
            Shape::List(Box::new(all.unwrap_or(Type {
                shape: Shape::Unknown,
                null: false,
            })))
        }
        Json::Object(fields) => Shape::Object(
            fields
                .iter()
                .map(|(key, value)| Field {
                    key: key.clone(),
                    of: type_of(value),
                    missing: false,
                })
                .collect(),
        ),
    };
    Type {
        null: *json == Json::Null,
        shape,
    }
}

fn merged(a: Type, b: Type) -> Type {
    let shape = match (a.shape, b.shape) {
        (Shape::Unknown, other) | (other, Shape::Unknown) => other,
        (Shape::Int(a), Shape::Int(b)) => Shape::Int(a.max(b)),
        (Shape::Int(_), Shape::Float) | (Shape::Float, Shape::Int(_)) => Shape::Float,
        (Shape::List(a), Shape::List(b)) => Shape::List(Box::new(merged(*a, *b))),
        (Shape::Object(mut all), Shape::Object(more)) => {
            for field in &mut all {
                field.missing |= !more.iter().any(|other| other.key == field.key);
            }
            for mut field in more {
                match all.iter_mut().find(|known| known.key == field.key) {
                    Some(known) => {
                        let missing = known.missing || field.missing;
                        known.of = merged(known.of.clone(), field.of);
                        known.missing = missing;
                    }
                    None => {
                        field.missing = true;
                        all.push(field);
                    }
                }
            }
            Shape::Object(all)
        }
        (a, b) if a == b => a,
        _ => Shape::Any,
    };
    Type {
        shape,
        null: a.null || b.null,
    }
}

/// A class to write.
struct Class {
    name: String,
    members: Vec<Member>,
}

struct Member {
    key: String,
    name: String,
    type_name: String,
    missing: bool,
}

struct Writer {
    target: Target,
    classes: Vec<Class>,
    shapes: Vec<(String, Vec<Field>)>,
    lists: bool,
    renamed: bool,
}

/// `orders` holds one `order` after another.
fn one_of(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with("ies") && lower.len() > 4 {
        format!("{}y", &name[..name.len() - 3])
    } else if ["sses", "xes", "ches", "shes"]
        .iter()
        .any(|end| lower.ends_with(end))
    {
        name[..name.len() - 2].to_string()
    } else if lower.ends_with('s') && !["ss", "us", "is"].iter().any(|end| lower.ends_with(end)) {
        name[..name.len() - 1].to_string()
    } else {
        name.to_string()
    }
}

const JAVA_WORDS: &str = " abstract assert boolean break byte case catch char class const continue default do double else enum extends final finally float for goto if implements import instanceof int interface long native new package private protected public return short static strictfp super switch synchronized this throw throws transient try void volatile while true false null _ ";
/// Names of the types used here, which a class of its own would hide.
const TAKEN: [&str; 14] = [
    "Object",
    "String",
    "Integer",
    "Long",
    "Double",
    "Boolean",
    "List",
    "Data",
    "JsonProperty",
    "BigInteger",
    "Array",
    "Record",
    "Class",
    "Override",
];

fn unused(name: String, used: &BTreeSet<String>) -> String {
    if !used.contains(&name) {
        return name;
    }
    let mut n = 2;
    while used.contains(&format!("{name}{n}")) {
        n += 1;
    }
    format!("{name}{n}")
}

fn starting_right(name: String) -> String {
    match name.chars().next() {
        None => "value".to_string(),
        Some(c) if c.is_ascii_digit() => format!("_{name}"),
        Some(_) => name,
    }
}

impl Writer {
    /// The name of the class for `fields`, written when there is none like it.
    fn class(&mut self, wanted: &str, fields: &[Field]) -> String {
        let mut wanted = starting_right(pascal(wanted));
        if TAKEN.contains(&wanted.as_str()) {
            wanted.push_str("Value");
        }
        let alike = self.shapes.iter().find(|(name, known)| {
            name.trim_end_matches(|c: char| c.is_ascii_digit()) == wanted && known == fields
        });
        if let Some((name, _)) = alike {
            return name.clone();
        }
        let used = self.shapes.iter().map(|(name, _)| name.clone()).collect();
        let name = unused(wanted, &used);
        self.shapes.push((name.clone(), fields.to_vec()));
        let at = self.classes.len();
        self.classes.push(Class {
            name: name.clone(),
            members: Vec::new(),
        });
        let mut names = BTreeSet::new();
        let mut members = Vec::new();
        for field in fields {
            let mut own = starting_right(camel(&field.key));
            if JAVA_WORDS.contains(&format!(" {own} ")) {
                own.push('_');
            }
            let own = unused(own, &names);
            names.insert(own.clone());
            self.renamed |= own != field.key;
            let nothing = field.missing || field.of.null;
            members.push(Member {
                type_name: self.type_name(&field.key, &field.of, nothing),
                key: field.key.clone(),
                name: own,
                missing: field.missing,
            });
        }
        self.classes[at].members = members;
        name
    }

    /// How the target writes `of`, a value of `key`; `boxed` where Java takes no `int`.
    fn type_name(&mut self, key: &str, of: &Type, boxed: bool) -> String {
        let script = self.target == Target::TypeScript;
        let pick = |plain: &str, object: &str, typescript: &str| {
            let java = if boxed { object } else { plain };
            if script { typescript } else { java }.to_string()
        };
        let mut name = match &of.shape {
            Shape::Unknown | Shape::Any => pick("Object", "Object", "unknown"),
            Shape::Bool => pick("boolean", "Boolean", "boolean"),
            Shape::Int(Width::Int) => pick("int", "Integer", "number"),
            Shape::Int(Width::Long) => pick("long", "Long", "number"),
            Shape::Int(Width::Big) => {
                pick("java.math.BigInteger", "java.math.BigInteger", "number")
            }
            Shape::Float => pick("double", "Double", "number"),
            Shape::Text => pick("String", "String", "string"),
            Shape::List(item) => {
                self.lists = true;
                let item = self.type_name(&one_of(key), item, true);
                return match script {
                    true if item.contains(' ') => format!("({item})[]"),
                    true => format!("{item}[]"),
                    false => format!("List<{item}>"),
                } + if script && of.null { " | null" } else { "" };
            }
            Shape::Object(fields) => self.class(key, fields),
        };
        if script && of.null && name != "unknown" {
            name.push_str(" | null");
        }
        name
    }

    fn java(&self, class: &Class, root: bool, indent: &str, out: &mut String) {
        let nested = if root { &self.classes[1..] } else { &[] };
        let property = |member: &Member| {
            let differs = member.name != member.key;
            differs.then(|| format!("@JsonProperty({})", quoted(&member.key)))
        };
        let inner = format!("{indent}    ");
        if self.target == Target::Record {
            let parts: Vec<String> = class
                .members
                .iter()
                .map(|m| {
                    let note = property(m).map(|p| p + " ").unwrap_or_default();
                    format!("\n{inner}{note}{} {}", m.type_name, m.name)
                })
                .collect();
            let end = if parts.is_empty() {
                String::new()
            } else {
                format!("\n{indent}")
            };
            out.push_str(&format!(
                "{indent}public record {}({}{end}) {{",
                class.name,
                parts.join(",")
            ));
        } else {
            if self.target == Target::Lombok {
                out.push_str(&format!("{indent}@Data\n"));
            }
            let fixed = if root { "" } else { "static " };
            out.push_str(&format!("{indent}public {fixed}class {} {{\n", class.name));
            for member in &class.members {
                if let Some(property) = property(member) {
                    out.push_str(&format!("{inner}{property}\n"));
                }
                out.push_str(&format!(
                    "{inner}private {} {};\n",
                    member.type_name, member.name
                ));
            }
            if self.target == Target::Java {
                for Member {
                    name, type_name, ..
                } in &class.members
                {
                    let upper = pascal(name);
                    let get = if type_name == "boolean" { "is" } else { "get" };
                    // `getClass` is every object's.
                    let upper = if upper == "Class" {
                        "Class_".to_string()
                    } else {
                        upper
                    };
                    out.push_str(&format!(
                        "\n{inner}public {type_name} {get}{upper}() {{\n{inner}    return {name};\n{inner}}}\n\n{inner}public void set{upper}({type_name} {name}) {{\n{inner}    this.{name} = {name};\n{inner}}}\n"
                    ));
                }
            }
        }
        for (at, class) in nested.iter().enumerate() {
            let first = at == 0 && self.target == Target::Record;
            out.push_str(if first { "\n" } else { "" });
            if at > 0 || self.target != Target::Record {
                out.push('\n');
            }
            self.java(class, false, &inner, out);
        }
        let open = self.target != Target::Record || !nested.is_empty();
        out.push_str(&format!("{}}}\n", if open { indent } else { "" }));
    }

    fn typescript(&self) -> String {
        let written: Vec<String> = self
            .classes
            .iter()
            .map(|class| {
                let fields: String = class
                    .members
                    .iter()
                    .map(|m| {
                        let plain = m.key.chars().enumerate().all(|(at, c)| {
                            c == '_' || c == '$' || c.is_alphabetic() || (at > 0 && c.is_numeric())
                        });
                        let key = if plain && !m.key.is_empty() {
                            m.key.clone()
                        } else {
                            quoted(&m.key)
                        };
                        let mark = if m.missing { "?" } else { "" };
                        format!("  {key}{mark}: {};\n", m.type_name)
                    })
                    .collect();
                format!("export interface {} {{\n{fields}}}\n", class.name)
            })
            .collect();
        written.join("\n")
    }
}

fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// The code for `json`, whose outermost object is called `name`; a list stands for its items.
/// `tools.json-not-object` when there is no object.
pub fn write(json: &Json, name: &str, target: Target) -> Result<String> {
    let mut of = type_of(json);
    while let Shape::List(item) = of.shape {
        of = *item;
    }
    let Shape::Object(fields) = of.shape else {
        return Err(Error::new("tools.json-not-object"));
    };
    let mut writer = Writer {
        target,
        classes: Vec::new(),
        shapes: Vec::new(),
        lists: false,
        renamed: false,
    };
    let name = if pascal(name).is_empty() {
        "Root"
    } else {
        name
    };
    writer.class(name, &fields);
    if target == Target::TypeScript {
        return Ok(writer.typescript());
    }
    let mut out = String::new();
    for (needed, import) in [
        (
            writer.renamed,
            "com.fasterxml.jackson.annotation.JsonProperty",
        ),
        (writer.lists, "java.util.List"),
        (target == Target::Lombok, "lombok.Data"),
    ] {
        if needed {
            out.push_str(&format!("import {import};\n"));
        }
    }
    if !out.is_empty() {
        out.push('\n');
    }
    writer.java(&writer.classes[0], true, "", &mut out);
    Ok(out)
}

#[cfg(test)]
#[path = "classes_test.rs"]
mod tests;
