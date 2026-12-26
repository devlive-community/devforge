//! What the schemas of a project declare, put together: types with what every `extend` adds,
//! and directives.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value as Json;

use crate::parse::{Definition, Field, File, Kind, Span, TypeRef, parse};

/// The names files with the answer to an introspection query usually have.
const ANSWERS: &[&str] = &["schema.json", "graphql.schema.json", "introspection.json"];
pub const SCALARS: &[&str] = &["Int", "Float", "String", "Boolean", "ID"];

/// Whether the file named `name` holds GraphQL, or may.
pub fn is_ours(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let ends = [".graphql", ".graphqls", ".gql"]
        .iter()
        .any(|e| name.ends_with(e));
    ends || ANSWERS.contains(&name.as_str())
}

/// A file as it was read.
#[derive(Debug)]
pub struct Source {
    pub path: PathBuf,
    /// Its text; for the answer to an introspection query, the schema it tells of.
    pub text: String,
    pub file: File,
    /// Whether places in the text are places in the file.
    pub written: bool,
}

impl Source {
    pub fn new(path: &Path, text: &str) -> Self {
        let json = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"));
        let text = if json { told(text) } else { text.to_string() };
        Self {
            path: path.to_path_buf(),
            file: parse(&text),
            text,
            written: !json,
        }
    }
}

fn type_text(json: &Json) -> String {
    let inner = || type_text(&json["ofType"]);
    match json["kind"].as_str() {
        Some("NON_NULL") => format!("{}!", inner()),
        Some("LIST") => format!("[{}]", inner()),
        _ => json["name"].as_str().unwrap_or("Unknown").to_string(),
    }
}

fn names(json: &Json) -> Vec<&str> {
    let all = json.as_array().into_iter().flatten();
    all.filter_map(|one| one["name"].as_str()).collect()
}

/// The schema the answer to an introspection query tells of, as it would be written.
fn told(answer: &str) -> String {
    let Ok(json) = serde_json::from_str::<Json>(answer) else {
        return String::new();
    };
    let schema = [&json["__schema"], &json["data"]["__schema"]];
    let Some(schema) = schema.into_iter().find(|s| s.is_object()) else {
        return String::new();
    };
    let about = |json: &Json, indent: &str| match json["description"].as_str() {
        Some(text) if !text.is_empty() => {
            let text = text.replace("\"\"\"", "\\\"\"\"");
            format!("{indent}\"\"\"\n{text}\n\"\"\"\n")
        }
        _ => String::new(),
    };
    let fields = |list: &Json| -> String {
        let mut out = String::new();
        for field in list.as_array().into_iter().flatten() {
            let name = field["name"].as_str().unwrap_or_default();
            out.push_str(&about(field, "  "));
            out.push_str(&format!("  {name}"));
            let args = field["args"].as_array().filter(|a| !a.is_empty());
            if let Some(args) = args {
                let one = |arg: &Json| {
                    let name = arg["name"].as_str().unwrap_or_default();
                    let default = arg["defaultValue"].as_str();
                    let default = default.map(|d| format!(" = {d}")).unwrap_or_default();
                    format!("{name}: {}{default}", type_text(&arg["type"]))
                };
                let args: Vec<String> = args.iter().map(one).collect();
                out.push_str(&format!("({})", args.join(", ")));
            }
            if field["type"].is_object() {
                out.push_str(&format!(": {}", type_text(&field["type"])));
            }
            if let Some(default) = field["defaultValue"].as_str() {
                out.push_str(&format!(" = {default}"));
            }
            if field["isDeprecated"] == true {
                out.push_str(" @deprecated");
            }
            out.push('\n');
        }
        out
    };
    let mut out = String::from("schema {\n");
    for operation in ["query", "mutation", "subscription"] {
        if let Some(name) = schema[format!("{operation}Type")]["name"].as_str() {
            out.push_str(&format!("  {operation}: {name}\n"));
        }
    }
    out.push_str("}\n");
    for ty in schema["types"].as_array().into_iter().flatten() {
        let name = ty["name"].as_str().unwrap_or_default();
        if name.starts_with("__") || SCALARS.contains(&name) {
            continue;
        }
        out.push_str(&about(ty, ""));
        let interfaces = names(&ty["interfaces"]);
        let implements = if interfaces.is_empty() {
            String::new()
        } else {
            format!(" implements {}", interfaces.join(" & "))
        };
        out.push_str(&match ty["kind"].as_str() {
            Some("OBJECT") => format!("type {name}{implements} {{\n{}}}\n", fields(&ty["fields"])),
            Some("INTERFACE") => {
                format!(
                    "interface {name}{implements} {{\n{}}}\n",
                    fields(&ty["fields"])
                )
            }
            Some("INPUT_OBJECT") => format!("input {name} {{\n{}}}\n", fields(&ty["inputFields"])),
            Some("ENUM") => format!("enum {name} {{\n{}}}\n", fields(&ty["enumValues"])),
            Some("UNION") => format!(
                "union {name} = {}\n",
                names(&ty["possibleTypes"]).join(" | ")
            ),
            _ => format!("scalar {name}\n"),
        });
    }
    out
}

/// A place in one of the files.
#[derive(Debug, Clone)]
pub struct At {
    pub source: Arc<Source>,
    pub span: Span,
}

impl At {
    pub fn text(&self) -> &str {
        self.span.of(&self.source.text)
    }
}

/// A field, an argument or a value, with where it is declared.
#[derive(Debug, Clone)]
pub struct Member {
    pub name: String,
    pub at: At,
    /// The whole declaration.
    pub whole: Span,
    /// The name of its type; empty for the value of an enum.
    pub of: String,
    /// Its type as written.
    pub shown: String,
    /// Whether a value has to be given for it.
    pub required: bool,
    pub args: Vec<Member>,
    pub about: String,
    pub deprecated: bool,
}

#[derive(Debug, Clone)]
pub struct Type {
    pub name: String,
    pub kind: Kind,
    pub at: At,
    pub whole: Span,
    pub members: Vec<Member>,
    /// The interfaces it has, or what a union is made of.
    pub others: Vec<String>,
    pub about: String,
}

impl Type {
    pub fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.name == name)
    }

    /// Whether something of it is selected in braces.
    pub fn has_parts(&self) -> bool {
        matches!(self.kind, Kind::Object | Kind::Interface | Kind::Union)
    }

    /// Whether values can be given as it.
    pub fn is_given(&self) -> bool {
        matches!(self.kind, Kind::Input | Kind::Enum | Kind::Scalar)
    }
}

#[derive(Debug, Clone)]
pub struct Directive {
    pub name: String,
    pub at: At,
    pub whole: Span,
    pub args: Vec<Member>,
    pub about: String,
}

#[derive(Debug, Clone, Default)]
pub struct Schema {
    pub types: HashMap<String, Type>,
    pub directives: HashMap<String, Directive>,
    roots: HashMap<String, String>,
}

/// What every schema has.
const BUILT_IN: &str = "scalar Int\nscalar Float\nscalar String\nscalar Boolean\nscalar ID\n\
directive @skip(if: Boolean!) on FIELD\n\
directive @include(if: Boolean!) on FIELD\n\
directive @deprecated(reason: String = \"No longer supported\") on FIELD_DEFINITION\n\
directive @specifiedBy(url: String!) on SCALAR\n\
directive @oneOf on INPUT_OBJECT\n";

fn member(source: &Arc<Source>, field: &Field) -> Member {
    let text = &source.text;
    let deprecated = field
        .directives
        .iter()
        .any(|d| d.name.of(text) == "deprecated");
    let TypeRef {
        name,
        span,
        required,
    } = &field.ty;
    Member {
        name: field.name.of(text).to_string(),
        at: At {
            source: Arc::clone(source),
            span: field.name,
        },
        whole: field.span,
        of: name.of(text).to_string(),
        shown: span.of(text).to_string(),
        required: *required && field.default.is_none(),
        args: field.args.iter().map(|arg| member(source, arg)).collect(),
        about: field.about.clone(),
        deprecated,
    }
}

impl Schema {
    /// The schema of `sources`, the one asked about first. A project may hold several: of a
    /// type declared more than once, the declaration nearest to the first file counts.
    pub fn new(sources: &[Arc<Source>]) -> Self {
        let mut schema = Self::default();
        let mut near: Vec<&Arc<Source>> = sources.iter().collect();
        if let Some(first) = sources.first() {
            let shared = |other: &Path| {
                let pairs = first.path.components().zip(other.components());
                pairs.take_while(|(a, b)| a == b).count()
            };
            near.sort_by_key(|source| std::cmp::Reverse(shared(&source.path)));
        }
        let built_in = Arc::new(Source {
            path: PathBuf::new(),
            text: BUILT_IN.into(),
            file: parse(BUILT_IN),
            written: false,
        });
        near.insert(0, &built_in);
        // What is added to a type comes after the type itself.
        for extends in [false, true] {
            for source in &near {
                schema.add(source, extends);
            }
        }
        schema
    }

    fn add(&mut self, source: &Arc<Source>, extensions: bool) {
        let text = &source.text;
        let at = |span| At {
            source: Arc::clone(source),
            span,
        };
        for definition in &source.file.definitions {
            match definition {
                Definition::Type(def) if def.extends == extensions => {
                    let name = def.name.of(text).to_string();
                    let members = def.fields.iter().map(|field| member(source, field));
                    let others = def.others.iter().map(|other| other.of(text).to_string());
                    if let Some(known) = self.types.get_mut(&name) {
                        if extensions {
                            known.members.extend(members);
                            known.others.extend(others);
                        }
                        continue;
                    }
                    // One that only is added to, as in a service of a federation.
                    let ty = Type {
                        name: name.clone(),
                        kind: def.kind,
                        at: at(def.name),
                        whole: def.span,
                        members: members.collect(),
                        others: others.collect(),
                        about: def.about.clone(),
                    };
                    self.types.insert(name, ty);
                }
                Definition::Directive(def) if !extensions => {
                    let name = def.name.of(text).to_string();
                    let directive = || Directive {
                        name: name.clone(),
                        at: at(def.name),
                        whole: def.span,
                        args: def.args.iter().map(|arg| member(source, arg)).collect(),
                        about: def.about.clone(),
                    };
                    self.directives
                        .entry(name.clone())
                        .or_insert_with(directive);
                }
                Definition::Schema { roots, .. } if !extensions => {
                    for (operation, ty) in roots {
                        let operation = operation.of(text).to_string();
                        self.roots
                            .entry(operation)
                            .or_insert_with(|| ty.of(text).to_string());
                    }
                }
                _ => {}
            }
        }
    }

    /// The type operations of `kind` (`query`…) start at.
    pub fn root(&self, kind: &str) -> Option<&Type> {
        let usual = match kind {
            "mutation" => "Mutation",
            "subscription" => "Subscription",
            _ => "Query",
        };
        let name = self.roots.get(kind).map_or(usual, String::as_str);
        self.types.get(name)
    }

    /// Whether there is a schema operations can be checked with.
    pub fn is_known(&self) -> bool {
        self.root("query").is_some()
    }

    /// The names of the objects that a value of the type `name` can be.
    pub fn possible<'a>(&'a self, name: &'a str) -> Vec<&'a str> {
        let Some(ty) = self.types.get(name) else {
            return Vec::new();
        };
        match ty.kind {
            Kind::Union => ty.others.iter().map(String::as_str).collect(),
            Kind::Interface => {
                let has = |other: &&Type| {
                    other.kind == Kind::Object && other.others.iter().any(|o| o == name)
                };
                let types = self.types.values().filter(has);
                types.map(|ty| ty.name.as_str()).collect()
            }
            _ => vec![name],
        }
    }
}

#[cfg(test)]
#[path = "schema_test.rs"]
mod tests;
