//! Completion and hover from a JSON file's schema.

use std::sync::Arc;

use devforge_json_ide::{Document, place};
use devforge_json_schema::suggest::{self, Spot, Writing, only};
use devforge_json_schema::{About, Chosen, Guide, Loader, Settings, Span, Step};
use serde_json::Value;

/// A file that is asked about, and where its schema comes from.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    pub loader: &'a Arc<Loader>,
    pub settings: &'a Settings,
    pub path: &'a str,
    pub text: &'a str,
    pub offset: usize,
}

struct Json;

impl Writing for Json {
    fn key(&self, name: &str) -> String {
        Value::from(name).to_string()
    }

    fn value(&self, value: &Value) -> Option<String> {
        Some(value.to_string())
    }

    fn entry(&self, written: &str, about: &About) -> String {
        let blank = if only(about, "string") && about.values.is_empty() {
            "\"${1}\""
        } else if only(about, "array") {
            "[${1}]"
        } else if only(about, "object") {
            "\\{\n\t${1}\n\\}"
        } else {
            "${1}"
        };
        format!("{written}: {blank}")
    }
}

impl Asked<'_> {
    fn guide<T>(&self, question: impl Fn(&Guide<'_>) -> T) -> Option<T> {
        let declared = Document::parse(self.text).declared_schema();
        let declared = declared.map(|(url, at)| (url, Span::new(at.start, at.end)));
        let schema = Chosen::of(self.loader, self.settings, self.path, declared)?;
        schema.ask(self.loader, self.settings, |set, url| {
            let guide = Guide::new(set, url);
            let answer = question(&guide);
            (answer, guide.missing())
        })
    }
}

pub fn complete(asked: &Asked<'_>) -> Vec<Value> {
    let Some(place) = place::at(asked.text, asked.offset) else {
        return Vec::new();
    };
    let spot = Spot {
        span: place.span,
        here: &asked.text[place.span.start..place.span.end],
        followed: place.followed,
        after: if place.comma { "," } else { "" },
    };
    match &place.beside {
        Some(given) => {
            let members = asked.guide(|guide| guide.members(&place.path));
            let mut members = members.unwrap_or_default();
            members.retain(|member| !given.contains(&member.name));
            suggest::names(members, spot, &Json)
        }
        None => {
            let about = asked.guide(|guide| guide.about(&place.path)).flatten();
            about.map_or_else(Vec::new, |about| suggest::values(&about, spot, &Json))
        }
    }
}

/// What the schema says of the key or value there, as Markdown.
pub fn hover(asked: &Asked<'_>) -> Option<(String, Span)> {
    let (path, span) = place::standing(asked.text, asked.offset)?;
    let about = asked.guide(|guide| guide.about(&path))??;
    let name = path.iter().rev().find_map(|step| match step {
        Step::Key(name) => Some(name),
        Step::Item(_) => None,
    })?;
    Some((suggest::describe(name, &about, &Json)?, span))
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
