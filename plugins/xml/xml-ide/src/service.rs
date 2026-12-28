//! Completion by the schemas of the project, and what the names of a document lead to. The text
//! completed is not finished yet, so it is read up to the cursor only.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::Span;
use crate::check::shape_in;
use crate::content::fit;
use crate::schema::{Def, File, Name, Part, Particle, Schema, Shape, Simple, XS};
use crate::tree::{self, Element, Scope};

/// An element open at the cursor.
#[derive(Debug)]
struct Open {
    written: String,
    name: Name,
    attributes: Vec<(String, String)>,
    scope: Scope,
    /// The elements inside it that are finished.
    children: Vec<Name>,
}

/// What is being written at the cursor, and where it begins.
#[derive(Debug, PartialEq, Eq)]
enum Writing {
    Tag(usize),
    Closing(usize),
    Attribute(usize),
    Value(String, usize),
    Text(usize),
    /// A comment, a declaration and the like.
    Other,
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':')
}

/// The elements open at the end of `text`, the innermost last (the one whose tag is being
/// written among them), and what is being written there.
fn read(text: &str) -> (Vec<Open>, Writing) {
    let mut open: Vec<Open> = Vec::new();
    let mut at = 0;
    loop {
        let Some(found) = text[at..].find('<') else {
            return (open, Writing::Text(at));
        };
        at += found;
        let rest = &text[at..];
        let skipped = [
            ("<!--", "-->"),
            ("<![CDATA[", "]]>"),
            ("<?", "?>"),
            ("<!", ">"),
        ];
        if let Some((_, end)) = skipped.iter().find(|(start, _)| rest.starts_with(start)) {
            match rest.find(end) {
                Some(found) => at += found + end.len(),
                None => return (open, Writing::Other),
            }
            continue;
        }
        if let Some(name) = rest.strip_prefix("</") {
            let Some(end) = name.find('>') else {
                return (open, Writing::Closing(at + 2));
            };
            let written = name[..end].trim();
            if let Some(found) = open.iter().rposition(|o| o.written == written) {
                let name = open[found].name.clone();
                open.truncate(found);
                if let Some(parent) = open.last_mut() {
                    parent.children.push(name);
                }
            }
            at += 2 + end + 1;
            continue;
        }
        let start = at + 1;
        let end = |from: usize| {
            let found = text[from..].find(|c| !is_name(c));
            found.map_or(text.len(), |found| from + found)
        };
        at = end(start);
        if at == text.len() {
            return (open, Writing::Tag(start));
        }
        let written = text[start..at].to_string();
        let mut attributes: Vec<(String, String)> = Vec::new();
        // How the tag ends: whether it closes the element too, or what is written in it.
        let ended = loop {
            at += text[at..].len() - text[at..].trim_start().len();
            let rest = &text[at..];
            if rest.is_empty() {
                break Err(Writing::Attribute(at));
            } else if rest.starts_with("/>") {
                at += 2;
                break Ok(true);
            } else if rest.starts_with('>') {
                at += 1;
                break Ok(false);
            } else if rest.starts_with('<') {
                // Another tag begins although this one is not finished.
                break Ok(false);
            }
            let from = at;
            at = end(from);
            if at == text.len() {
                break Err(Writing::Attribute(from));
            }
            if at == from {
                at += rest.chars().next().map_or(1, char::len_utf8);
                continue;
            }
            let name = text[from..at].to_string();
            let after = text[at..].trim_start();
            let Some(value) = after.strip_prefix('=').map(str::trim_start) else {
                continue;
            };
            let Some(quote) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
                at = text.len() - value.len();
                continue;
            };
            let from = text.len() - value.len() + 1;
            match text[from..].find(quote) {
                Some(found) => {
                    attributes.push((name, tree::unescape(&text[from..from + found])));
                    at = from + found + 1;
                }
                None => break Err(Writing::Value(name, from)),
            }
        };
        let outer = open
            .last()
            .map(|o| Arc::clone(&o.scope))
            .unwrap_or_default();
        let declared = attributes.iter().map(|(n, v)| (n.as_str(), v.as_str()));
        let scope = tree::scope_with(&outer, declared);
        let uri = tree::namespace(&scope, &written).to_string();
        let name = (uri, tree::split(&written).1.to_string());
        if ended == Ok(true) {
            if let Some(parent) = open.last_mut() {
                parent.children.push(name);
            }
            continue;
        }
        open.push(Open {
            written,
            name,
            attributes,
            scope,
            children: Vec::new(),
        });
        if let Err(writing) = ended {
            return (open, writing);
        }
    }
}

/// What the innermost of `open` may have, by the elements around it.
fn shape_of<'a>(schema: &Schema<'a>, open: &[Open]) -> Option<Rc<Shape<'a>>> {
    let (root, inner) = open.split_first()?;
    let mut shape = schema.shape(schema.element(&root.name)?);
    for element in inner {
        shape = schema.shape(schema.child(&shape, &element.name)?);
    }
    Some(shape)
}

/// All elements `content` has anywhere.
fn elements<'a>(schema: &Schema<'a>, content: &Particle<'a>, found: &mut Vec<(Name, Def<'a>)>) {
    match &content.part {
        Part::Element(name, def) => {
            for one in schema.standing_for(name, *def) {
                if !found.iter().any(|(known, _)| *known == one.0) {
                    found.push(one);
                }
            }
        }
        Part::Sequence(all) | Part::Choice(all) | Part::All(all) => {
            all.iter().for_each(|p| elements(schema, p, found));
        }
        Part::Any(_) => {}
    }
}

/// `name` as a document writes it where `scope` holds.
fn written(scope: &Scope, (uri, name): &Name, attribute: bool) -> String {
    let default = scope.get("").map_or("", String::as_str);
    if uri.is_empty() || (!attribute && default == uri) {
        return name.clone();
    }
    let prefix = scope.iter().find(|(p, u)| !p.is_empty() && *u == uri);
    prefix.map_or_else(|| name.clone(), |(prefix, _)| format!("{prefix}:{name}"))
}

fn item(label: &str, kind: &str, insert: String, span: Span, about: &str) -> Value {
    let mut item = json!({ "label": label, "kind": kind, "insert": insert,
                           "start": span.start, "end": span.end });
    if !about.is_empty() {
        item["documentation"] = json!(about);
    }
    item
}

/// The tag of the element `label` from its name on, with a field for each thing to fill in.
fn tag<'a>(schema: &Schema<'a>, scope: &Scope, label: &str, def: Def<'a>) -> String {
    let shape = schema.shape(def);
    let mut out = label.to_string();
    let mut field = 0;
    for attribute in shape.attributes.iter().filter(|a| a.required) {
        field += 1;
        let name = written(scope, &attribute.name, true);
        out.push_str(&format!(" {name}=\"${{{field}}}\""));
    }
    if shape.holds() {
        out.push_str(&format!(">${{{}}}</{label}>", field + 1));
    } else {
        out.push_str("/>");
    }
    out
}

fn template(mut item: Value) -> Value {
    item["snippet"] = json!(true);
    item
}

/// The schemas for what is written up to the cursor.
fn schema_for<'a>(files: &'a [Arc<File>], path: &Path, open: &[Open]) -> Option<Schema<'a>> {
    let root = open.first()?;
    let attributes = root.attributes.iter();
    let attributes: Vec<_> = attributes.map(|(n, v)| (n.as_str(), v.as_str())).collect();
    let uris = open
        .iter()
        .flat_map(|o| o.scope.values().map(String::as_str));
    Schema::of(files, path, &attributes, &uris.collect())
}

/// What can be written at `offset` of `text`, the document at `path`.
pub fn complete(files: &[Arc<File>], path: &Path, text: &str, offset: usize) -> Vec<Value> {
    if !text.is_char_boundary(offset) {
        return Vec::new();
    }
    let (open, writing) = read(&text[..offset]);
    let after = &text[offset..];
    // The rest of the name the cursor is in is replaced too.
    let end = offset + after.find(|c| !is_name(c)).unwrap_or(after.len());
    if let Writing::Closing(start) = writing {
        let Some(open) = open.last() else {
            return Vec::new();
        };
        let close = if text[end..].starts_with('>') {
            ""
        } else {
            ">"
        };
        let insert = format!("{}{close}", open.written);
        return vec![item(
            &open.written,
            "class",
            insert,
            Span { start, end },
            "",
        )];
    }
    let Some(schema) = schema_for(files, path, &open) else {
        return Vec::new();
    };
    let (Some(shape), Some(inner)) = (shape_of(&schema, &open), open.last()) else {
        return Vec::new();
    };
    match writing {
        Writing::Tag(start) => {
            let Some(content) = &shape.content else {
                return Vec::new();
            };
            let fit = fit(&schema, content, &inner.children);
            let mut names = fit.next;
            if fit.reached < inner.children.len() {
                // What is there does not fit already: anything may be what is missing.
                names.clear();
                elements(&schema, content, &mut names);
            }
            if !fit.any.is_empty() {
                // Those the document has a name for.
                let known = |uri: &String| inner.scope.values().any(|one| one == uri);
                for one in schema.globals() {
                    let (uri, _) = &one.0;
                    if known(uri)
                        && fit.any.iter().any(|wild| wild.accepts(uri))
                        && !names.iter().any(|(name, _)| *name == one.0)
                    {
                        names.push(one);
                    }
                }
            }
            // A tag that goes on after the cursor gets another name only.
            let rest = text[end..].trim_start_matches([' ', '\t']);
            let alone = rest.is_empty() || rest.starts_with(['\n', '\r', '<']);
            let one = |(name, def)| {
                let label = written(&inner.scope, &name, false);
                let about = about(&schema, def);
                let span = Span { start, end };
                if alone {
                    let insert = tag(&schema, &inner.scope, &label, def);
                    template(item(&label, "class", insert, span, &about))
                } else {
                    item(&label, "class", label.clone(), span, &about)
                }
            };
            names.into_iter().map(one).collect()
        }
        Writing::Attribute(start) => {
            let later = after.split(['<', '>']).next().unwrap_or_default();
            let given = |label: &str| {
                let mut later = later.split([' ', '\t', '\n', '\r']);
                inner.attributes.iter().any(|(name, _)| name == label)
                    || later.any(|word| word.split_once('=').is_some_and(|(n, _)| n == label))
            };
            let valued = text[end..].starts_with('=');
            let mut known: Vec<_> = shape.attributes.iter().collect();
            known.sort_by_key(|a| !a.required);
            let labels = known
                .into_iter()
                .map(|a| (written(&inner.scope, &a.name, true), a));
            let labels = labels.filter(|(label, _)| !given(label));
            let one = |(label, a): (String, &crate::schema::Attribute<'_>)| {
                let about = a.def.about();
                let span = Span { start, end };
                if valued {
                    item(&label, "property", label.clone(), span, &about)
                } else {
                    let insert = format!("{label}=\"${{1}}\"");
                    template(item(&label, "property", insert, span, &about))
                }
            };
            labels.map(one).collect()
        }
        Writing::Value(name, start) => {
            let known = shape.attributes.iter();
            let mut known = known.filter(|a| written(&inner.scope, &a.name, true) == name);
            let stop = after.find(['"', '\'', '<', '>', '\n']);
            let end = offset + stop.unwrap_or(0);
            let simple = known.next().map(|a| &a.simple);
            simple.map_or_else(Vec::new, |simple| values(simple, Span { start, end }))
        }
        Writing::Text(at) if inner.children.is_empty() => {
            let typed = &text[at..offset];
            let start = offset - typed.trim_start().len();
            let end = offset + after.find(['<', '\n']).unwrap_or(0);
            let simple = shape.text.as_ref();
            simple.map_or_else(Vec::new, |simple| values(simple, Span { start, end }))
        }
        Writing::Text(_) | Writing::Closing(_) | Writing::Other => Vec::new(),
    }
}

fn values(simple: &Simple<'_>, span: Span) -> Vec<Value> {
    let about = |value: &str| {
        let mut known = simple.values.iter();
        let known = known.find(|(one, _)| one == value);
        known.map(|(_, def)| def.about()).unwrap_or_default()
    };
    let one = |value: &str| item(value, "enumMember", value.to_string(), span, &about(value));
    simple.offered().into_iter().map(one).collect()
}

/// What the documentation of an element, or else of its type, says.
fn about<'a>(schema: &Schema<'a>, def: Def<'a>) -> String {
    let own = def.about();
    if !own.is_empty() {
        return own;
    }
    schema.type_of(def).map(Def::about).unwrap_or_default()
}

/// What stands at the cursor.
struct Spot<'a> {
    span: Span,
    name: String,
    def: Def<'a>,
    about: String,
    values: Vec<String>,
}

fn inside(span: Span, offset: usize) -> bool {
    span.start <= offset && offset <= span.end
}

/// The attributes of schemas whose value names something the schema declares.
fn reference<'a>(schema: &Schema<'a>, root: &Element, offset: usize) -> Option<Spot<'a>> {
    let mut pending = vec![root];
    while let Some(element) = pending.pop() {
        pending.extend(&element.children);
        for attribute in &element.attributes {
            if element.uri != XS || !inside(attribute.value_span, offset) {
                continue;
            }
            let name = (
                tree::namespace(&element.scope, &attribute.value).to_string(),
                tree::split(&attribute.value).1.to_string(),
            );
            let kind = match attribute.name.as_str() {
                "type" | "base" | "itemType" => "type",
                "substitutionGroup" => "element",
                "ref" => element.name.as_str(),
                _ => return None,
            };
            let def = schema.named(kind, &name)?;
            return Some(Spot {
                span: attribute.value_span,
                about: about(schema, def),
                name: name.1,
                def,
                values: Vec::new(),
            });
        }
    }
    None
}

fn spot<'a>(schema: &Schema<'a>, root: &Element, offset: usize) -> Option<Spot<'a>> {
    let def = schema.element(&(root.uri.clone(), root.name.clone()))?;
    let mut pending = vec![(root, def)];
    while let Some((element, def)) = pending.pop() {
        let names = [Some(element.name_span), element.end_span];
        let mut names = names.into_iter().flatten();
        if let Some(span) = names.find(|span| inside(*span, offset)) {
            return Some(Spot {
                span,
                name: element.name.clone(),
                about: about(schema, def),
                def,
                values: Vec::new(),
            });
        }
        let shape = shape_in(schema, element, def);
        for given in &element.attributes {
            let (on_name, on_value) = (
                inside(given.name_span, offset),
                inside(given.value_span, offset),
            );
            if !on_name && !on_value {
                continue;
            }
            let mut all = shape.attributes.iter();
            let known = all.find(|a| written(&element.scope, &a.name, true) == given.name)?;
            let mut values = known.simple.values.iter();
            if on_value && let Some((value, def)) = values.find(|(one, _)| *one == given.value) {
                return Some(Spot {
                    span: given.value_span,
                    name: value.clone(),
                    about: def.about(),
                    def: *def,
                    values: Vec::new(),
                });
            }
            let offered = known.simple.offered().into_iter().map(str::to_string);
            return on_name.then(|| Spot {
                span: given.name_span,
                name: given.name.clone(),
                about: known.def.about(),
                def: known.def,
                values: offered.collect(),
            });
        }
        for child in &element.children {
            let name = (child.uri.clone(), child.name.clone());
            pending.extend(schema.child(&shape, &name).map(|def| (child, def)));
        }
    }
    None
}

/// The schemas for the finished document `root` at `path`.
pub fn schema_of<'a>(files: &'a [Arc<File>], path: &Path, root: &Element) -> Option<Schema<'a>> {
    let attributes = root.attributes.iter();
    let attributes: Vec<_> = attributes
        .map(|a| (a.name.as_str(), a.value.as_str()))
        .collect();
    let mut uris = BTreeSet::new();
    let mut pending = vec![root];
    while let Some(element) = pending.pop() {
        uris.insert(element.uri.as_str());
        pending.extend(&element.children);
    }
    Schema::of(files, path, &attributes, &uris)
}

fn spot_at<T>(
    files: &[Arc<File>],
    path: &Path,
    text: &str,
    offset: usize,
    answer: impl FnOnce(&Spot<'_>) -> T,
) -> Option<T> {
    let root = tree::parse(text)?;
    if root.uri == XS && root.name == "schema" {
        let schema = Schema::of_file(files, path)?;
        return reference(&schema, &root, offset).as_ref().map(answer);
    }
    let schema = schema_of(files, path, &root)?;
    spot(&schema, &root, offset).as_ref().map(answer)
}

/// Where what stands at `offset` is declared.
pub fn definition(
    files: &[Arc<File>],
    path: &Path,
    text: &str,
    offset: usize,
) -> Option<(PathBuf, Span)> {
    spot_at(files, path, text, offset, |spot| {
        let node = spot.def.node;
        let named = ["name", "value", "ref"];
        let named = named.iter().find_map(|name| node.attribute_of(name));
        let span = named.map_or(node.name_span, |a| a.value_span);
        (spot.def.file.path.clone(), span)
    })
}

/// What the schema says about what stands at `offset`, as Markdown.
pub fn hover(
    files: &[Arc<File>],
    path: &Path,
    text: &str,
    offset: usize,
) -> Option<(String, Span)> {
    spot_at(files, path, text, offset, |spot| {
        let mut said = format!("**{}**", spot.name);
        if !spot.about.is_empty() {
            said.push_str(&format!("\n\n{}", spot.about));
        }
        if !spot.values.is_empty() {
            let values: Vec<String> = spot.values.iter().map(|v| format!("`{v}`")).collect();
            said.push_str(&format!("\n\n{}", values.join(", ")));
        }
        (said, spot.span)
    })
}

/// The problems the document `text` at `path` has by the project's schemas; none when it goes
/// by none of them.
pub fn problems(files: &[Arc<File>], path: &Path, text: &str) -> Vec<crate::Diagnostic> {
    let Some(root) = tree::parse(text) else {
        return Vec::new();
    };
    let schema = schema_of(files, path, &root);
    schema.map_or_else(Vec::new, |schema| crate::check::check(&schema, &root))
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
