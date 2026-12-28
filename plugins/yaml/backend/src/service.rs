//! What a YAML file's schema says of it: problems, completion and hover.

use std::sync::Arc;

use devforge_json_schema::suggest::{self, Spot, Writing, only};
use devforge_json_schema::{
    About, Chosen, Guide, Loader, Outcome, Settings, Severity, Span, Status, Step, validate,
};
use devforge_yaml_ide::{Diagnostic, documents, is_plain_text, place};
use serde_json::{Value, json};

/// A file that is asked about, and where its schema comes from.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    pub loader: &'a Arc<Loader>,
    pub settings: &'a Settings,
    pub path: &'a str,
    pub text: &'a str,
    pub offset: usize,
    /// How many columns one level is.
    pub indent: usize,
}

/// The schema a comment `# yaml-language-server: $schema=<where>` before the first value
/// names, with its place.
fn declared(text: &str) -> Option<(String, Span)> {
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let shown = line.trim();
        if !shown.is_empty() && !shown.starts_with(['#', '%']) && shown != "---" {
            return None;
        }
        if shown.starts_with('#')
            && let Some((before, url)) = line.split_once("$schema=")
            && before.trim_start_matches(['#', ' ', '\t']).trim_end() == "yaml-language-server:"
        {
            let url = url.split_whitespace().next()?;
            let at = start + before.len() + "$schema=".len();
            return Some((url.to_string(), Span::new(at, at + url.len())));
        }
        start += line.len();
    }
    None
}

impl Asked<'_> {
    fn schema(&self) -> Option<Chosen> {
        Chosen::of(self.loader, self.settings, self.path, declared(self.text))
    }

    fn guide<T>(&self, question: impl Fn(&Guide<'_>) -> T) -> Option<T> {
        self.schema()?.ask(self.loader, self.settings, |set, url| {
            let guide = Guide::new(set, url);
            let answer = question(&guide);
            (answer, guide.missing())
        })
    }
}

struct Yaml {
    flow: bool,
    /// How many columns below the start of the line an entry of the key goes.
    deeper: usize,
}

/// `text` as a scalar: plain where that reads as the same text.
fn string(text: &str) -> String {
    if is_plain_text(text) {
        text.to_string()
    } else {
        Value::from(text).to_string()
    }
}

impl Writing for Yaml {
    fn key(&self, name: &str) -> String {
        string(name)
    }

    fn value(&self, value: &Value) -> Option<String> {
        Some(match value {
            Value::String(text) => string(text),
            // What is JSON is YAML, too.
            value => value.to_string(),
        })
    }

    fn entry(&self, written: &str, about: &About) -> String {
        let deeper = " ".repeat(self.deeper);
        if only(about, "object") && self.flow {
            format!("{written}: \\{{ ${{1}} \\}}")
        } else if only(about, "array") && self.flow {
            format!("{written}: [${{1}}]")
        } else if only(about, "object") {
            format!("{written}:\n{deeper}${{1}}")
        } else if only(about, "array") {
            format!("{written}:\n{deeper}- ${{1}}")
        } else {
            format!("{written}: ${{1}}")
        }
    }
}

/// What the schema finds wrong with the file.
pub fn problems(asked: &Asked<'_>) -> Vec<Diagnostic> {
    let Some(schema) = asked.schema() else {
        return Vec::new();
    };
    let found = schema.ask(asked.loader, asked.settings, |set, url| {
        let mut all = Vec::new();
        let mut wanted = Vec::new();
        for value in documents(asked.text) {
            let Outcome { problems, missing } = validate(set, url, &value);
            all.extend(problems);
            wanted.extend(missing);
        }
        (all, wanted)
    });
    let mut out: Vec<Diagnostic> = found
        .unwrap_or_default()
        .into_iter()
        .map(|problem| {
            let shown = &asked.text[problem.span.start..problem.span.end];
            let line = shown.find(['\n', '\r']).unwrap_or(shown.len());
            Diagnostic {
                start: problem.span.start,
                end: problem.span.start + line,
                severity: match problem.severity {
                    Severity::Warning => "warning",
                    Severity::Info => "info",
                },
                key: problem.key,
                params: problem
                    .params
                    .into_iter()
                    .map(|(name, value)| (name.to_string(), json!(value)))
                    .collect(),
            }
        })
        .collect();
    if let (Some(at), Status::Unavailable) = (schema.at, schema.status) {
        out.push(Diagnostic {
            start: at.start,
            end: at.end,
            severity: "warning",
            key: "json.schema.unavailable",
            params: [("url".to_string(), json!(schema.url))].into(),
        });
    }
    out
}

pub fn complete(asked: &Asked<'_>) -> Vec<Value> {
    let Some(place) = place::at(asked.text, asked.offset) else {
        return Vec::new();
    };
    let writing = Yaml {
        flow: place.flow,
        deeper: place.inset + asked.indent,
    };
    let spot = Spot {
        span: place.span,
        here: &asked.text[place.span.start..place.span.end],
        followed: place.followed,
        after: "",
    };
    let mut items = Vec::new();
    if let Some((path, given)) = &place.key {
        let members = asked.guide(|guide| guide.members(path));
        let mut members = members.unwrap_or_default();
        members.retain(|member| !given.contains(&member.name));
        items.extend(suggest::names(members, spot, &writing));
    }
    if let Some(path) = &place.value
        && let Some(about) = asked.guide(|guide| guide.about(path)).flatten()
    {
        items.extend(suggest::values(&about, spot, &writing));
    }
    items
}

/// What the schema says of the key or value there, as Markdown.
pub fn hover(asked: &Asked<'_>) -> Option<(String, Span)> {
    let (path, span) = place::standing(asked.text, asked.offset)?;
    let about = asked.guide(|guide| guide.about(&path))??;
    let name = path.iter().rev().find_map(|step| match step {
        Step::Key(name) => Some(name),
        Step::Item(_) => None,
    })?;
    let writing = Yaml {
        flow: false,
        deeper: asked.indent,
    };
    Some((suggest::describe(name, &about, &writing)?, span))
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
