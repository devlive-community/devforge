//! Problems a document has by its schemas.

use std::collections::BTreeMap;
use std::rc::Rc;

use serde_json::Value;

use crate::content::fit;
use crate::schema::{Def, Kind, Name, Schema, Shape, Simple};
use crate::tree::{self, Element};
use crate::{Diagnostic, Span};

const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
/// The most problems told of one document.
const MOST: usize = 200;
/// The most names a message lists.
const NAMED: usize = 8;

/// The namespace and name of an attribute; one without a prefix is of none.
fn attribute_name(element: &Element, name: &str) -> Name {
    let (prefix, local) = tree::split(name);
    let uri = if prefix.is_empty() {
        ""
    } else {
        tree::namespace(&element.scope, name)
    };
    (uri.to_string(), local.to_string())
}

fn is_own(element: &Element, name: &str) -> bool {
    let prefix = tree::split(name).0;
    name == "xmlns" || matches!(prefix, "xmlns" | "xml") || attribute_name(element, name).0 == XSI
}

/// What `element`, declared by `def`, may have: by the type it names itself, if it does.
pub fn shape_in<'a>(schema: &Schema<'a>, element: &Element, def: Def<'a>) -> Rc<Shape<'a>> {
    let own = element
        .attributes
        .iter()
        .find(|a| tree::split(&a.name).1 == "type" && attribute_name(element, &a.name).0 == XSI);
    let own = own.and_then(|a| {
        let uri = tree::namespace(&element.scope, &a.value).to_string();
        schema.shape_of_type(&(uri, tree::split(&a.value).1.to_string()))
    });
    own.map_or_else(|| schema.shape(def), Rc::new)
}

fn listed(names: Vec<&str>) -> String {
    let more = if names.len() > NAMED { ", …" } else { "" };
    let names: Vec<&str> = names.into_iter().take(NAMED).collect();
    format!("{}{more}", names.join(", "))
}

struct Checker<'s, 'a> {
    schema: &'s Schema<'a>,
    found: Vec<Diagnostic>,
}

/// The problems of the document `root`.
pub fn check(schema: &Schema<'_>, root: &Element) -> Vec<Diagnostic> {
    let mut checker = Checker {
        schema,
        found: Vec::new(),
    };
    let name = (root.uri.clone(), root.name.clone());
    match schema.element(&name) {
        None => checker.tell(
            root.name_span,
            "xml.schema.unknown-root",
            &[("name", &root.name)],
        ),
        Some(def) => {
            let mut pending = vec![(root, def)];
            while let Some((element, def)) = pending.pop() {
                if checker.found.len() >= MOST {
                    break;
                }
                let shape = shape_in(schema, element, def);
                if !shape.open {
                    checker.attributes(element, &shape);
                    checker.content(element, &shape);
                }
                for child in &element.children {
                    let name = (child.uri.clone(), child.name.clone());
                    pending.extend(schema.child(&shape, &name).map(|def| (child, def)));
                }
            }
        }
    }
    checker.found
}

impl<'a> Checker<'_, 'a> {
    fn tell(&mut self, span: Span, key: &'static str, params: &[(&str, &str)]) {
        let params: BTreeMap<String, Value> = params
            .iter()
            .map(|(name, value)| ((*name).to_string(), Value::from(*value)))
            .collect();
        self.found.push(Diagnostic {
            start: span.start,
            end: span.end,
            severity: "error",
            key,
            params,
        });
    }

    fn value(&mut self, span: Span, value: &str, simple: &Simple<'_>) {
        if simple.accepts(value) {
            return;
        }
        let expected = listed(simple.offered());
        match simple.kind {
            Kind::Integer if expected.is_empty() => {
                self.tell(span, "xml.schema.integer", &[("value", value)]);
            }
            Kind::Number if expected.is_empty() => {
                self.tell(span, "xml.schema.number", &[("value", value)]);
            }
            _ => {
                let params = [("value", value), ("expected", expected.as_str())];
                self.tell(span, "xml.schema.value", &params);
            }
        }
    }

    fn attributes(&mut self, element: &Element, shape: &Shape<'a>) {
        let mut given = Vec::new();
        for attribute in &element.attributes {
            if is_own(element, &attribute.name) {
                continue;
            }
            let name = attribute_name(element, &attribute.name);
            match shape.attributes.iter().find(|a| a.name == name) {
                Some(known) => {
                    // An empty value has no place of its own.
                    let span = if attribute.value_span.start < attribute.value_span.end {
                        attribute.value_span
                    } else {
                        attribute.name_span
                    };
                    self.value(span, &attribute.value, &known.simple);
                }
                None if shape.any_attribute => {}
                None => self.tell(
                    attribute.name_span,
                    "xml.schema.unknown-attribute",
                    &[("name", &attribute.name), ("element", &element.name)],
                ),
            }
            given.push(name);
        }
        let missing = shape.attributes.iter().filter(|a| a.required);
        for one in missing.filter(|a| !given.contains(&a.name)) {
            self.tell(
                element.name_span,
                "xml.schema.missing-attribute",
                &[("name", &one.name.1), ("element", &element.name)],
            );
        }
    }

    fn content(&mut self, element: &Element, shape: &Shape<'a>) {
        // An element may say that it has no value.
        let nil = |a: &tree::Attribute| tree::split(&a.name).1 == "nil" && a.value == "true";
        if element.attributes.iter().any(nil) {
            return;
        }
        if let Some(simple) = &shape.text {
            if let Some(child) = element.children.first() {
                let params = [("name", child.name.as_str()), ("parent", &element.name)];
                self.tell(child.name_span, "xml.schema.not-allowed", &params);
            } else {
                let span = if element.text.is_empty() {
                    element.name_span
                } else {
                    element.text_span
                };
                self.value(span, &element.text, simple);
            }
            return;
        }
        if !shape.mixed && !element.text.is_empty() {
            self.tell(
                element.text_span,
                "xml.schema.text",
                &[("name", &element.name)],
            );
        }
        let Some(content) = &shape.content else {
            if let Some(child) = element.children.first() {
                let params = [("name", child.name.as_str()), ("parent", &element.name)];
                self.tell(child.name_span, "xml.schema.not-allowed", &params);
            }
            return;
        };
        let names = |e: &Element| (e.uri.clone(), e.name.clone());
        let children: Vec<Name> = element.children.iter().map(names).collect();
        let fit = fit(self.schema, content, &children);
        if fit.whole {
            return;
        }
        let expected = listed(
            fit.next
                .iter()
                .map(|((_, name), _)| name.as_str())
                .collect(),
        );
        match element.children.get(fit.reached) {
            None => {
                let params = [("name", element.name.as_str()), ("expected", &expected)];
                self.tell(element.name_span, "xml.schema.incomplete", &params);
            }
            Some(child) => {
                let known = self.schema.child(shape, &children[fit.reached]).is_some();
                if known && !expected.is_empty() {
                    let params = [("name", child.name.as_str()), ("expected", &expected)];
                    self.tell(child.name_span, "xml.schema.misplaced", &params);
                } else if known {
                    let params = [("name", child.name.as_str()), ("parent", &element.name)];
                    self.tell(child.name_span, "xml.schema.too-many", &params);
                } else {
                    let params = [("name", child.name.as_str()), ("parent", &element.name)];
                    self.tell(child.name_span, "xml.schema.not-allowed", &params);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "check_test.rs"]
mod tests;
