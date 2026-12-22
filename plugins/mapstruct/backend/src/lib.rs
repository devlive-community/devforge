//! The MapStruct plugin: the properties `@Mapping`'s `target` and `source` name in mappers.
//!
//! - The language service `mapstruct` (implementation `paths`), beside the Java plugins' own:
//!   `completion` of those paths and `definition` of a property in one.
//! - The file checker `mapstruct` (implementation `mappings`): properties the mapped classes do
//!   not have.
//!
//! The paths are read from the file's text (see [`mappings`]), the mapper's methods and the
//! classes from the Java plugin's model of the sources ([`JAVA_MODEL`], methods `annotated` and
//! `types`). A path belongs to the first method after it.

pub mod classes;
pub mod mappings;

use std::path::{Path, PathBuf};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::classes::{Classes, Lookup, Method, Place, Properties, Type, class_of, simple};
use crate::mappings::Side;

/// The Java plugin's service describing the sources.
pub const JAVA_MODEL: &str = "devforge:java/model@1.0.0";
const MAPPER: &str = "org.mapstruct.Mapper";
const TIMEOUT: Duration = Duration::from_secs(60);

/// What the plugin asks the IDE: the Java model's `method` with `args`.
pub trait Host {
    fn types(&self, method: &str, args: Value) -> Result<Vec<Type>>;
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

/// What a mapper's method maps.
struct Mapping {
    target: String,
    /// Its source parameters: name, class and place.
    sources: Vec<(String, String)>,
}

impl Mapping {
    /// What `method` maps; none when that is no one object, such as a list.
    fn of(method: &Method) -> Option<Self> {
        let marked = |annotations: &[classes::Annotation], name: &str| {
            annotations.iter().any(|a| simple(&a.name) == name)
        };
        let updated = method
            .parameters
            .iter()
            .find(|p| marked(&p.annotations, "MappingTarget"));
        let target = class_of(updated.map_or(&method.return_type, |p| &p.ty));
        let sources: Vec<(String, String)> = method
            .parameters
            .iter()
            .filter(|p| {
                !["MappingTarget", "Context", "TargetType"]
                    .iter()
                    .any(|name| marked(&p.annotations, name))
            })
            .map(|p| (p.name.clone(), class_of(&p.ty)))
            .collect();
        (target != "void").then_some(Self { target, sources })
    }
}

/// The mappers' methods the file at `path` declares, read from `text`, in order.
fn methods(path: &Path, text: &str, host: &dyn Host) -> Result<Vec<Method>> {
    let args = json!({ "path": path, "annotations": [MAPPER], "text": text });
    let mut methods: Vec<Method> = host
        .types("annotated", args)?
        .into_iter()
        .filter(|ty| ty.path == path)
        .flat_map(|ty| ty.methods)
        .filter(|m| m.start.is_some())
        .collect();
    methods.sort_by_key(|m| m.start);
    Ok(methods)
}

/// What the path at `at` maps, among `methods`.
fn mapping_of(methods: &[Method], at: usize) -> Option<Mapping> {
    methods
        .iter()
        .find(|m| m.start.is_some_and(|start| start > at))
        .and_then(Mapping::of)
}

/// The project's classes, as asked about from the file at `path`.
fn classes<'a>(path: &'a Path, host: &'a dyn Host) -> Classes<'a> {
    Classes::new(move |name| {
        let args = json!({ "path": path, "names": [name] });
        host.types("types", args).ok()?.into_iter().next()
    })
}

/// Where a path leads, name by name.
enum Followed {
    /// The class its last name leads to, if known, and that name's declaration.
    To(Option<String>, Option<Place>),
    /// Name `at` is no property of `class`; none for the sources together.
    Missing {
        at: usize,
        class: Option<String>,
    },
    Unknown,
}

/// Follows the names `path` on `side` of `mapping`.
fn follow(path: &[&str], side: Side, mapping: &Mapping, classes: &Classes) -> Followed {
    let Some(first) = path.first() else {
        return Followed::Unknown;
    };
    let mut reached: (Option<String>, Option<Place>) = match side {
        Side::Target => match classes.property(&mapping.target, first) {
            Lookup::Found { target, place } => (target, place),
            Lookup::Missing => {
                return Followed::Missing {
                    at: 0,
                    class: Some(mapping.target.clone()),
                };
            }
            Lookup::Unknown => return Followed::Unknown,
        },
        // A parameter, else a property of one.
        Side::Source => match mapping.sources.iter().find(|(name, _)| name == first) {
            Some((_, class)) => (Some(class.clone()), None),
            None => {
                let mut unknown = mapping.sources.is_empty();
                let found = mapping.sources.iter().find_map(|(_, class)| {
                    match classes.property(class, first) {
                        Lookup::Found { target, place } => Some((target, place)),
                        Lookup::Missing => None,
                        Lookup::Unknown => {
                            unknown = true;
                            None
                        }
                    }
                });
                match found {
                    Some(found) => found,
                    None if unknown => return Followed::Unknown,
                    None => return Followed::Missing { at: 0, class: None },
                }
            }
        },
    };
    for (at, name) in path.iter().enumerate().skip(1) {
        let Some(class) = reached.0 else {
            return Followed::Unknown;
        };
        reached = match classes.property(&class, name) {
            Lookup::Found { target, place } => (target, place),
            Lookup::Missing => {
                return Followed::Missing {
                    at,
                    class: Some(class),
                };
            }
            Lookup::Unknown => return Followed::Unknown,
        };
    }
    Followed::To(reached.0, reached.1)
}

/// The line and column, from 1, of byte `offset` of `text`.
fn position(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset];
    let start = before.rfind('\n').map_or(0, |at| at + 1);
    (
        before.matches('\n').count() + 1,
        before[start..].chars().count() + 1,
    )
}

/// `check` of the file at `path`, whose text is `text`.
pub fn check(path: &Path, text: &str, host: &dyn Host) -> Result<Value> {
    let paths = mappings::paths(text);
    if paths.is_empty() {
        return Ok(json!({ "findings": [] }));
    }
    let methods = methods(path, text, host)?;
    let classes = classes(path, host);
    let mut findings: Vec<Value> = Vec::new();
    for written in paths {
        let Some(mapping) = mapping_of(&methods, written.end) else {
            continue;
        };
        let places = mappings::names(text, written.start, written.end);
        let names: Vec<&str> = places.iter().map(|(a, b)| &text[*a..*b]).collect();
        // `target = "."` maps a whole object, and an empty name is still being typed.
        if names.iter().any(|name| name.is_empty()) {
            continue;
        }
        let Followed::Missing { at, class } = follow(&names, written.side, &mapping, &classes)
        else {
            continue;
        };
        let key = match (written.side, at, &class) {
            (Side::Target, 0, _) => "mapping.unknown-target",
            (_, _, None) => "mapping.unknown-source",
            _ => "mapping.unknown-property",
        };
        let (line, column) = position(text, places[at].0);
        findings.push(json!({
            "line": line, "column": column, "length": names[at].chars().count(),
            "severity": "error", "key": key, "source": "MapStruct",
            "params": { "name": names[at], "type": class.as_deref().map(simple) },
        }));
    }
    Ok(json!({ "findings": findings }))
}

#[derive(Debug, Deserialize)]
struct ServiceArgs {
    path: PathBuf,
    text: String,
    offset: usize,
}

/// `completion` or `definition` in a Java file (`{path, text, offset}`), inside a path.
pub fn answer(method: &str, args: Value, host: &dyn Host) -> Result<Value> {
    let ServiceArgs { path, text, offset } = parse(args)?;
    let none = match method {
        "completion" => json!({ "items": [] }),
        "definition" => json!([]),
        _ => return Err(Error::new("plugin.extension.unsupported").with("method", method)),
    };
    let written = mappings::paths(&text)
        .into_iter()
        .find(|p| (p.start..=p.end).contains(&offset));
    let Some(written) = written else {
        return Ok(none);
    };
    let Some(mapping) = mapping_of(&methods(&path, &text, host)?, written.end) else {
        return Ok(none);
    };
    let classes = classes(&path, host);
    let places = mappings::names(&text, written.start, written.end);
    let at = places
        .iter()
        .position(|(_, end)| offset <= *end)
        .unwrap_or_default();
    let names: Vec<&str> = places.iter().map(|(a, b)| &text[*a..*b]).collect();
    if method == "definition" {
        let place = match follow(&names[..=at], written.side, &mapping, &classes) {
            Followed::To(_, place) => place,
            _ => None,
        };
        return Ok(place.map_or(
            none,
            |place| json!([{ "path": place.path, "start": place.start, "end": place.end }]),
        ));
    }
    // What can be named here, and what of.
    let mut offered: Vec<(String, &str, String)> = Vec::new();
    let mut offer = |class: &str| {
        for name in classes.names(class) {
            offered.push((name, "field", simple(class).to_string()));
        }
    };
    if at > 0 {
        if let Followed::To(Some(class), _) = follow(&names[..at], written.side, &mapping, &classes)
        {
            offer(&class);
        }
    } else if written.side == Side::Target {
        offer(&mapping.target);
    } else {
        for (_, class) in &mapping.sources {
            offer(class);
        }
        for (name, class) in &mapping.sources {
            offered.push((name.clone(), "variable", simple(class).to_string()));
        }
    }
    let (start, end) = places[at];
    let items: Vec<Value> = offered
        .into_iter()
        .map(|(name, kind, detail)| {
            json!({ "label": name, "kind": kind, "detail": detail, "start": start, "end": end })
        })
        .collect();
    Ok(json!({ "items": items }))
}

/// The IDE, as the plugin asks it.
#[derive(Debug)]
struct HostOf<'a>(&'a Cx);

impl Host for HostOf<'_> {
    fn types(&self, method: &str, args: Value) -> Result<Vec<Type>> {
        let answer = self.0.call_service(JAVA_MODEL, method, args, TIMEOUT)?;
        serde_json::from_value(answer["types"].clone())
            .map_err(|e| Error::new("mapstruct.model-invalid").with("reason", e.to_string()))
    }
}

/// The plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct MapStructPlugin;

impl Plugin for MapStructPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        let host = HostOf(cx);
        match (implementation, method) {
            ("paths", _) => answer(method, args, &host),
            ("mappings", "check") => {
                let path = PathBuf::from(args["path"].as_str().unwrap_or_default());
                // Gone since: nothing to say of it.
                match std::fs::read_to_string(&path) {
                    Ok(text) => check(&path, &text, &host),
                    Err(_) => Ok(Value::Null),
                }
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
