//! JSON as it is written: the order of its keys is kept, and laying it out anew changes white
//! space only, never a number.

use std::fmt;

use devforge_base::{Error, Result};
use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

/// A JSON value with its keys in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool,
    /// A whole number, and whether it needs 64 bits, or more.
    Int(Width),
    Float,
    Text,
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

/// How many bits hold a whole number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Width {
    Int,
    Long,
    /// More than 64.
    Big,
}

struct Reading;

impl<'de> Visitor<'de> for Reading {
    type Value = Json;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> std::result::Result<Json, E> {
        Ok(Json::Null)
    }

    fn visit_bool<E>(self, _: bool) -> std::result::Result<Json, E> {
        Ok(Json::Bool)
    }

    fn visit_i64<E>(self, n: i64) -> std::result::Result<Json, E> {
        let small = i32::try_from(n).is_ok();
        Ok(Json::Int(if small { Width::Int } else { Width::Long }))
    }

    fn visit_u64<E>(self, n: u64) -> std::result::Result<Json, E> {
        Ok(Json::Int(if i32::try_from(n).is_ok() {
            Width::Int
        } else if i64::try_from(n).is_ok() {
            Width::Long
        } else {
            Width::Big
        }))
    }

    fn visit_f64<E>(self, _: f64) -> std::result::Result<Json, E> {
        Ok(Json::Float)
    }

    fn visit_str<E>(self, _: &str) -> std::result::Result<Json, E> {
        Ok(Json::Text)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> std::result::Result<Json, A::Error> {
        let mut list = Vec::new();
        while let Some(item) = items.next_element()? {
            list.push(item);
        }
        Ok(Json::List(list))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut fields: A) -> std::result::Result<Json, A::Error> {
        let mut object: Vec<(String, Json)> = Vec::new();
        while let Some((key, value)) = fields.next_entry::<String, Json>()? {
            // The last of two alike counts, as it does for readers of JSON.
            match object.iter_mut().find(|(k, _)| *k == key) {
                Some(field) => field.1 = value,
                None => object.push((key, value)),
            }
        }
        Ok(Json::Object(object))
    }
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(from: D) -> std::result::Result<Self, D::Error> {
        from.deserialize_any(Reading)
    }
}

fn wrong(error: &serde_json::Error) -> Error {
    Error::new("tools.json-invalid")
        .with("line", error.line().to_string())
        .with("column", error.column().to_string())
}

/// Reads `text`; `tools.json-invalid` with where it goes wrong.
pub fn read(text: &str) -> Result<Json> {
    serde_json::from_str(text).map_err(|error| wrong(&error))
}

/// `text` laid out with two spaces a level, or on one line with `short`.
pub fn laid_out(text: &str, short: bool) -> Result<String> {
    serde_json::from_str::<serde::de::IgnoredAny>(text).map_err(|error| wrong(&error))?;
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    let line = |out: &mut String, depth: usize| {
        if !short {
            out.push('\n');
            out.push_str(&"  ".repeat(depth));
        }
    };
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let mut taken = c.len_utf8();
        match c {
            c if c.is_ascii_whitespace() => {}
            '"' => {
                let mut escaped = false;
                let end = rest[1..].find(|c| {
                    let ends = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    ends
                });
                taken = end.map_or(rest.len(), |end| end + 2);
                out.push_str(&rest[..taken]);
            }
            '{' | '[' => {
                out.push(c);
                let after = rest[1..].trim_start().chars().next();
                if matches!(after, Some('}' | ']')) {
                    taken = rest[1..].find(['}', ']']).map_or(1, |at| at + 2);
                    out.push_str(rest[taken - 1..taken].trim());
                } else {
                    depth += 1;
                    line(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                line(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                line(&mut out, depth);
            }
            ':' => out.push_str(if short { ":" } else { ": " }),
            c => out.push(c),
        }
        rest = &rest[taken..];
    }
    Ok(out)
}

#[cfg(test)]
#[path = "json_test.rs"]
mod tests;
