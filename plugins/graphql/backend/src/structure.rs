//! What the editor shows of a document: colors, folds, the outline, selection ranges and
//! problems.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::parse::{Definition, Field, File, Kind, Selected, Selection, Span, TokenKind, TypeDef};
use crate::walk::{Found, Problem, Target};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutlineNode {
    pub name: String,
    pub detail: Option<String>,
    pub kind: &'static str,
    pub start: usize,
    pub end: usize,
    pub children: Vec<OutlineNode>,
}

/// Tokens of one style, as `[start, end, start, end, …]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Highlight {
    pub style: &'static str,
    pub spans: Vec<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Structure {
    pub folds: Vec<Span>,
    pub outline: Vec<OutlineNode>,
    pub ranges: Vec<Span>,
    pub diagnostics: Vec<Problem>,
    pub highlights: Vec<Highlight>,
}

const KEYWORDS: &[&str] = &[
    "query",
    "mutation",
    "subscription",
    "fragment",
    "on",
    "type",
    "interface",
    "input",
    "enum",
    "union",
    "scalar",
    "schema",
    "extend",
    "directive",
    "implements",
    "repeatable",
];

/// The names that are what they are whatever a schema says.
fn plain(text: &str, file: &File) -> HashMap<usize, &'static str> {
    fn selected(selection: &Selection, known: &mut HashMap<usize, &'static str>) {
        for item in &selection.items {
            match item {
                Selected::Field {
                    alias,
                    name,
                    args,
                    selection,
                    ..
                } => {
                    known.extend(alias.iter().chain([name]).map(|n| (n.start, "property")));
                    known.extend(args.given.iter().map(|(n, _)| (n.start, "parameter")));
                    if let Some(selection) = selection {
                        selected(selection, known);
                    }
                }
                Selected::Spread { name, .. } => {
                    known.insert(name.start, "function");
                }
                Selected::Inline { on, selection, .. } => {
                    known.extend(on.map(|on| (on.start, "type")));
                    selected(selection, known);
                }
            }
        }
    }
    let mut known = HashMap::new();
    for definition in &file.definitions {
        match definition {
            Definition::Operation(operation) => {
                known.extend(operation.name.map(|name| (name.start, "function")));
                selected(&operation.selection, &mut known);
            }
            Definition::Fragment(fragment) => selected(&fragment.selection, &mut known),
            Definition::Schema { roots, .. } => {
                known.extend(roots.iter().map(|(name, _)| (name.start, "property")));
            }
            Definition::Type(def) if def.kind == Kind::Enum => {
                known.extend(
                    def.fields
                        .iter()
                        .map(|value| (value.name.start, "constant")),
                );
            }
            _ => {}
        }
    }
    known.retain(|start, _| *start < text.len());
    known
}

fn highlights(text: &str, file: &File, found: &Found) -> Vec<Highlight> {
    let mut known: HashMap<usize, &'static str> = HashMap::new();
    for (span, target) in &found.names {
        let style = match target {
            Target::Type(_) => "type",
            Target::Member { .. } => "property",
            Target::Argument { .. } | Target::DirectiveArgument { .. } => "parameter",
            Target::Directive(_) => "annotation",
            Target::Fragment(_) => "function",
            Target::Variable { .. } => "constant",
        };
        known.insert(span.start, style);
    }
    known.extend(plain(text, file));
    let mut styles: BTreeMap<&'static str, Vec<Span>> = BTreeMap::new();
    for (index, token) in file.tokens.iter().enumerate() {
        let word = token.span.of(text);
        let style = match token.kind {
            TokenKind::Text => "string",
            TokenKind::Number => "number",
            TokenKind::Sign => {
                let next = file.tokens.get(index + 1);
                let style = next.and_then(|next| known.get(&next.span.start));
                match (word, style) {
                    ("$" | "@", Some(style)) => style,
                    _ => continue,
                }
            }
            TokenKind::Name => match known.get(&token.span.start) {
                Some(style) => style,
                None if KEYWORDS.contains(&word) => "keyword",
                None if matches!(word, "true" | "false" | "null") => "constant",
                None => continue,
            },
        };
        styles.entry(style).or_default().push(token.span);
    }
    styles.insert("comment", file.comments.clone());
    styles
        .into_iter()
        .filter(|(_, spans)| !spans.is_empty())
        .map(|(style, spans)| Highlight {
            style,
            spans: spans.iter().flat_map(|s| [s.start, s.end]).collect(),
        })
        .collect()
}

fn outline(text: &str, file: &File) -> Vec<OutlineNode> {
    let node = |name: &str, detail: Option<&str>, kind, span: Span, children| OutlineNode {
        name: name.to_string(),
        detail: detail.filter(|d| !d.is_empty()).map(Into::into),
        kind,
        start: span.start,
        end: span.end,
        children,
    };
    let of_type = |def: &TypeDef| {
        let inner = if def.kind == Kind::Enum {
            "constant"
        } else {
            "field"
        };
        let field = |f: &Field| {
            node(
                f.name.of(text),
                Some(f.ty.span.of(text)),
                inner,
                f.span,
                Vec::new(),
            )
        };
        let kind = match def.kind {
            Kind::Object | Kind::Input => "class",
            Kind::Interface | Kind::Union => "interface",
            Kind::Enum => "enum",
            Kind::Scalar => "constant",
        };
        let children = def.fields.iter().map(field).collect();
        node(
            def.name.of(text),
            def.extends.then_some("extend"),
            kind,
            def.span,
            children,
        )
    };
    let definitions = file.definitions.iter();
    let nodes = definitions.map(|definition| match definition {
        Definition::Type(def) => of_type(def),
        Definition::Directive(def) => {
            let name = format!("@{}", def.name.of(text));
            node(&name, None, "function", def.span, Vec::new())
        }
        Definition::Schema { span, .. } => node("schema", None, "module", *span, Vec::new()),
        Definition::Operation(operation) => {
            let kind = operation.kind.map_or("query", |kind| kind.of(text));
            let name = operation.name.map_or(kind, |name| name.of(text));
            let detail = operation.name.map(|_| kind);
            node(name, detail, "method", operation.span, Vec::new())
        }
        Definition::Fragment(fragment) => {
            let on = Some(fragment.on.of(text));
            node(
                fragment.name.of(text),
                on,
                "function",
                fragment.span,
                Vec::new(),
            )
        }
    });
    nodes.collect()
}

/// The structure of `text`, read as `file`, and what was `found` of it.
pub fn analyze(text: &str, file: &File, found: Found) -> Structure {
    let lines = |span: &Span| span.of(text).contains('\n');
    let mut folds: Vec<Span> = found.places.iter().map(|(span, _)| *span).collect();
    let mut ranges: Vec<Span> = found.names.iter().map(|(span, _)| *span).collect();
    for definition in &file.definitions {
        ranges.push(match definition {
            Definition::Type(def) => def.span,
            Definition::Directive(def) => def.span,
            Definition::Schema { span, .. } => *span,
            Definition::Operation(operation) => operation.span,
            Definition::Fragment(fragment) => fragment.span,
        });
    }
    ranges.extend(&folds);
    let descriptions = file.tokens.iter().filter(|t| t.kind == TokenKind::Text);
    folds.extend(descriptions.map(|t| t.span));
    folds.retain(lines);
    folds.sort_unstable();
    folds.dedup();
    ranges.retain(|span| span.start < span.end);
    ranges.sort_unstable();
    ranges.dedup();
    Structure {
        folds,
        outline: outline(text, file),
        ranges,
        highlights: highlights(text, file, &found),
        diagnostics: found.problems,
    }
}

#[cfg(test)]
#[path = "structure_test.rs"]
mod tests;
