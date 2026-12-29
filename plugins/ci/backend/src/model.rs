//! What a file of a CI service declares and what it names, whichever service it is for.

use std::path::{Path, PathBuf};

use devforge_json_schema::{Instance, Kind, Property, Span};
use serde_json::{Map, Value, json};

/// Reads a file as the editor has it, or as it is on disk.
pub type Read<'a> = &'a dyn Fn(&Path) -> Option<String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum What {
    Job,
    Step,
    Input,
    Secret,
    Output,
    Matrix,
    Stage,
    File,
}

/// One declared thing: `scope` is the job a step, an output or a matrix value belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Id {
    pub file: PathBuf,
    pub what: What,
    pub scope: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct Named {
    pub id: Id,
    /// The name as it is written, without quotes.
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Problem {
    pub span: Span,
    pub key: &'static str,
    pub params: Map<String, Value>,
    pub error: bool,
}

/// A file with its names.
#[derive(Debug, Clone, Default)]
pub struct Names {
    pub declared: Vec<Named>,
    pub used: Vec<Named>,
    pub problems: Vec<Problem>,
}

impl Names {
    pub fn problem(&mut self, span: Span, key: &'static str, params: Value) {
        self.report(span, key, params, true);
    }

    pub fn warning(&mut self, span: Span, key: &'static str, params: Value) {
        self.report(span, key, params, false);
    }

    fn report(&mut self, span: Span, key: &'static str, params: Value, error: bool) {
        let params = match params {
            Value::Object(params) => params,
            _ => Map::new(),
        };
        self.problems.push(Problem {
            span,
            key,
            params,
            error,
        });
    }
}

/// A file as it was read.
#[derive(Debug, Clone)]
pub struct Doc {
    pub path: PathBuf,
    pub text: String,
    /// Its last document that is a mapping: a GitLab file may begin with a header.
    pub root: Option<Instance>,
}

impl Doc {
    pub fn new(path: &Path, text: String) -> Self {
        let documents = devforge_yaml_api::documents(&text);
        let root = documents
            .into_iter()
            .rfind(|d| matches!(d.kind, Kind::Object(_)));
        Self {
            path: path.to_path_buf(),
            text,
            root,
        }
    }

    pub fn load(path: &Path, read: Read) -> Option<Self> {
        read(path).map(|text| Self::new(path, text))
    }

    pub fn of(&self, span: Span) -> &str {
        self.text.get(span.start..span.end).unwrap_or_default()
    }

    /// Where `name` is written in `span`, which may hold quotes too.
    pub fn word(&self, span: Span, name: &str) -> Span {
        self.of(span).find(name).map_or(span, |at| {
            Span::new(span.start + at, span.start + at + name.len())
        })
    }

    pub fn top(&self) -> &[Property] {
        self.root.as_ref().map(entries).unwrap_or_default()
    }
}

pub fn entries(value: &Instance) -> &[Property] {
    match &value.kind {
        Kind::Object(properties) => properties,
        _ => &[],
    }
}

pub fn get<'a>(value: &'a Instance, key: &str) -> Option<&'a Instance> {
    entries(value)
        .iter()
        .find(|p| p.key == key)
        .map(|p| &p.value)
}

pub fn text_of(value: &Instance) -> Option<&str> {
    match &value.kind {
        Kind::String(text) => Some(text),
        _ => None,
    }
}

/// The items of a list, or the one value written instead of a list.
pub fn items(value: &Instance) -> Vec<&Instance> {
    match &value.kind {
        Kind::Array(items) => items.iter().collect(),
        Kind::Null | Kind::Invalid => Vec::new(),
        _ => vec![value],
    }
}

pub fn holds(span: Span, offset: usize) -> bool {
    span.start <= offset && offset <= span.end
}

/// A problem as the platform's file checkers answer it: lines and columns from 1, in characters.
pub fn finding(text: &str, problem: &Problem) -> Value {
    let start = problem.span.start.min(text.len());
    let line_start = text[..start].rfind('\n').map_or(0, |at| at + 1);
    let shown = text[start..problem.span.end.clamp(start, text.len())]
        .lines()
        .next()
        .unwrap_or_default();
    json!({
        "line": text[..start].matches('\n').count() + 1,
        "column": text[line_start..start].chars().count() + 1,
        "length": shown.trim_end().chars().count().max(1),
        "severity": if problem.error { "error" } else { "warning" },
        "key": problem.key,
        "params": problem.params,
        "code": problem.key,
    })
}
