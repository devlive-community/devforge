//! What the editor shows of a TOML file: colors, folds, the outline, selection ranges and
//! problems, also those its schema finds.

use std::sync::Arc;

use devforge_json_schema::{Instance, Loader, Outcome, Settings, Severity, Span, Status, validate};

use crate::parse::{Document, Entry, Key, Kind, Value, parse};
use crate::shown::{self, OutlineNode, Structure, diagnostic};
use crate::tree::build;

/// How many rounds of loading the schemas a schema refers to one answer may take.
const MAX_ROUNDS: usize = 4;

/// A file with its value.
#[derive(Debug, Clone, PartialEq)]
pub struct Read {
    pub document: Document,
    pub root: Instance,
}

pub fn read(text: &str) -> Read {
    let mut document = parse(text);
    let root = build(&mut document);
    Read { document, root }
}

/// The schema a comment `#:schema <where>` at the top of the file names, with its place.
fn declared(text: &str, document: &Document) -> Option<(String, Span)> {
    let first = document.comments.first()?;
    if !text[..first.start]
        .trim_start_matches('\u{feff}')
        .trim()
        .is_empty()
    {
        return None;
    }
    let url = text[first.start..first.end].strip_prefix("#:schema")?;
    let start = first.end - url.trim_start().len();
    let url = url.trim();
    (!url.is_empty()).then(|| (url.to_string(), Span::new(start, start + url.len())))
}

/// The schema of a file, if it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    pub url: String,
    pub status: Status,
    /// Where the file itself names it.
    pub at: Option<Span>,
}

impl Schema {
    pub fn of(
        loader: &Arc<Loader>,
        settings: &Settings,
        path: &str,
        text: &str,
        document: &Document,
    ) -> Option<Self> {
        let declared = declared(text, document);
        let url = declared.as_ref().map(|(url, _)| url.as_str());
        let url = loader.choose(path, url, settings)?;
        let status = loader.ensure(&url, settings.download);
        let at = declared.map(|(_, at)| at);
        Some(Self { url, status, at })
    }

    /// Asks `question` of the schemas loaded, and again with those it found missing, as long
    /// as they are there at once. It answers with what is missing.
    pub fn ask<T>(
        &self,
        loader: &Arc<Loader>,
        settings: &Settings,
        question: impl Fn(&devforge_json_schema::SchemaSet, &str) -> (T, Vec<String>),
    ) -> Option<T> {
        if self.status != Status::Ready {
            return None;
        }
        for round in 1.. {
            let (answer, missing) = question(&loader.state().set, &self.url);
            let ready = |url: &&String| loader.ensure(url, settings.download) == Status::Ready;
            let loaded = missing.iter().filter(ready).count();
            if loaded == 0 || round >= MAX_ROUNDS {
                return Some(answer);
            }
        }
        None
    }
}

/// `[a.b]` as it is written, without quotes that are not needed.
fn names(keys: &[Key]) -> String {
    let names: Vec<&str> = keys.iter().map(|key| key.name.as_str()).collect();
    names.join(".")
}

struct Walk<'a> {
    text: &'a str,
    tokens: Vec<(Span, &'static str)>,
    folds: Vec<Span>,
    ranges: Vec<Span>,
}

impl Walk<'_> {
    fn fold(&mut self, span: Span) {
        if self.text[span.start..span.end].contains('\n') {
            self.folds.push(span);
        }
    }

    fn keys(&mut self, keys: &[Key], style: &'static str) {
        self.tokens.extend(keys.iter().map(|key| (key.span, style)));
        self.ranges.extend(keys.iter().map(|key| key.span));
    }

    fn entry(&mut self, entry: &Entry) {
        self.keys(&entry.keys, "property");
        self.ranges.push(entry.span);
        self.value(&entry.value);
    }

    fn value(&mut self, value: &Value) {
        self.ranges.push(value.span);
        match &value.kind {
            Kind::String(_) => {
                self.tokens.push((value.span, "string"));
                self.fold(value.span);
            }
            Kind::Number(_) | Kind::Date => self.tokens.push((value.span, "number")),
            Kind::Bool(_) => self.tokens.push((value.span, "constant")),
            Kind::Array(items) => {
                self.fold(value.span);
                items.iter().for_each(|item| self.value(item));
            }
            Kind::Table(entries) => {
                self.fold(value.span);
                entries.iter().for_each(|entry| self.entry(entry));
            }
            Kind::Invalid => {}
        }
    }
}

fn outline_entries(text: &str, entries: &[Entry]) -> Vec<OutlineNode> {
    let named = entries.iter().filter(|entry| !entry.keys.is_empty());
    let node = |entry: &Entry| {
        let (kind, detail, children) = match &entry.value.kind {
            Kind::Table(entries) => ("module", None, outline_entries(text, entries)),
            Kind::Array(_) => ("array", None, Vec::new()),
            Kind::Invalid => ("property", None, Vec::new()),
            _ => {
                let written = &text[entry.value.span.start..entry.value.span.end];
                let line = written.lines().next().unwrap_or_default();
                ("property", Some(line.to_string()), Vec::new())
            }
        };
        OutlineNode {
            name: names(&entry.keys),
            detail,
            kind,
            start: entry.span.start,
            end: entry.span.end,
            children,
        }
    };
    named.map(node).collect()
}

fn outline(text: &str, document: &Document) -> Vec<OutlineNode> {
    let mut nodes = outline_entries(text, &document.entries);
    nodes.extend(document.tables.iter().map(|table| {
        // One of several is told from the others by what it is called.
        let called = table
            .entries
            .iter()
            .find_map(|entry| match &entry.value.kind {
                Kind::String(name) if table.array && names(&entry.keys) == "name" => {
                    Some(name.clone())
                }
                _ => None,
            });
        OutlineNode {
            name: names(&table.keys),
            detail: called,
            kind: "module",
            start: table.header.start,
            end: table.end,
            children: outline_entries(text, &table.entries),
        }
    }));
    nodes
}

/// The structure of the file at `path` holding `text`.
pub fn analyze(loader: &Arc<Loader>, settings: &Settings, path: &str, text: &str) -> Structure {
    let Read { document, root } = read(text);
    let mut walk = Walk {
        text,
        tokens: Vec::new(),
        folds: Vec::new(),
        ranges: Vec::new(),
    };
    let comments = document.comments.iter().map(|span| (*span, "comment"));
    walk.tokens.extend(comments);
    document.entries.iter().for_each(|entry| walk.entry(entry));
    for table in &document.tables {
        walk.keys(&table.keys, "type");
        let whole = Span::new(table.header.start, table.end);
        walk.ranges.extend([table.header, whole]);
        walk.fold(whole);
        table.entries.iter().for_each(|entry| walk.entry(entry));
    }
    let problems = document.problems.iter().map(|problem| {
        let severity = if problem.warning { "warning" } else { "error" };
        let name = problem.name.iter().map(|name| ("name", name.clone()));
        diagnostic(text, problem.span, severity, problem.key, name.collect())
    });
    let mut diagnostics: Vec<_> = problems.collect();
    if let Some(schema) = Schema::of(loader, settings, path, text, &document) {
        let outcome = schema.ask(loader, settings, |set, url| {
            let Outcome { problems, missing } = validate(set, url, &root);
            (problems, missing)
        });
        diagnostics.extend(outcome.into_iter().flatten().map(|problem| {
            let severity = match problem.severity {
                Severity::Warning => "warning",
                Severity::Info => "info",
            };
            diagnostic(text, problem.span, severity, problem.key, problem.params)
        }));
        if let (Some(at), Status::Unavailable) = (schema.at, schema.status) {
            let url = vec![("url", schema.url)];
            diagnostics.push(diagnostic(
                text,
                at,
                "warning",
                "json.schema.unavailable",
                url,
            ));
        }
    }
    diagnostics.sort_by_key(|d| (d.start, d.end));
    Structure {
        folds: shown::ranges(walk.folds),
        outline: outline(text, &document),
        ranges: shown::ranges(walk.ranges),
        diagnostics,
        highlights: shown::highlights(walk.tokens),
    }
}

#[cfg(test)]
#[path = "structure_test.rs"]
pub(crate) mod tests;
