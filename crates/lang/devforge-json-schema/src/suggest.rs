//! What a schema offers at a place of a file, as the items of a language service: names of
//! properties, values, and what one is for. Each language says how it writes them
//! ([`Writing`]).

use serde_json::{Value, json};

use crate::guide::{About, Member};
use crate::instance::Span;

/// How a language writes keys and values.
pub trait Writing {
    /// `name` as a key.
    fn key(&self, name: &str) -> String;
    /// `value`; nothing when the language has no word for it.
    fn value(&self, value: &Value) -> Option<String>;
    /// A new entry for the key `written` (escaped for a snippet) whose value is told by
    /// `about`, as a snippet with the caret where it is to be filled in.
    fn entry(&self, written: &str, about: &About) -> String;
}

/// Where a name or a value goes.
#[derive(Debug, Clone, Copy)]
pub struct Spot<'a> {
    pub span: Span,
    /// What stands there now.
    pub here: &'a str,
    /// Whether the name has its value already, so that only the name is written.
    pub followed: bool,
    /// What has to follow, such as a comma before the next entry.
    pub after: &'a str,
}

/// Whether a value `about` tells of can only be of the type `name`.
pub fn only(about: &About, name: &str) -> bool {
    matches!(&about.types[..], [one] if one == name)
}

/// `text` as it stands for itself in a snippet.
pub fn literal(text: &str) -> String {
    text.replace('{', "\\{").replace('}', "\\}")
}

fn documentation(about: &About) -> Option<String> {
    about.description.clone().or_else(|| about.title.clone())
}

/// The items for `members`: what has to be there first, what is on its way out last.
pub fn names(mut members: Vec<Member>, spot: Spot<'_>, writing: &dyn Writing) -> Vec<Value> {
    members.sort_by_key(|member| (member.about.deprecated, !member.required));
    let quote = spot.here.chars().next().filter(|c| matches!(c, '"' | '\''));
    let item = |member: Member| {
        let mut item = json!({
            "label": member.name, "kind": "property",
            "start": spot.span.start, "end": spot.span.end,
            "detail": member.about.types.join(" | "),
            "deprecated": member.about.deprecated,
        });
        let written = match quote {
            Some(quote) => {
                item["filter"] = json!(format!("{quote}{}{quote}", member.name));
                Value::from(member.name.as_str()).to_string()
            }
            None => writing.key(&member.name),
        };
        item["insert"] = if spot.followed {
            json!(written)
        } else {
            item["snippet"] = json!(true);
            let entry = writing.entry(&literal(&written), &member.about);
            json!(format!("{entry}{}", spot.after))
        };
        if let Some(text) = documentation(&member.about) {
            item["documentation"] = json!(text);
        }
        item
    };
    members.into_iter().map(item).collect()
}

/// The items for the values `about` lists, both booleans where it takes one, and its default.
pub fn values(about: &About, spot: Spot<'_>, writing: &dyn Writing) -> Vec<Value> {
    let mut listed = about.values.clone();
    if listed.is_empty() && about.types.iter().any(|name| name == "boolean") {
        listed = vec![(json!(true), None), (json!(false), None)];
    }
    if let Some(default) = &about.default
        && !listed.iter().any(|(value, _)| value == default)
        && !matches!(default, Value::Array(_) | Value::Object(_))
    {
        listed.push((default.clone(), None));
    }
    let item = |(value, told): &(Value, Option<String>)| {
        let written = writing.value(value)?;
        let mut item = json!({
            "label": written, "kind": "value",
            "start": spot.span.start, "end": spot.span.end,
        });
        if !spot.after.is_empty() {
            item["insert"] = json!(format!("{written}{}", spot.after));
        }
        if let Some(told) = told {
            item["documentation"] = json!(told);
        }
        Some(item)
    };
    listed.iter().filter_map(item).collect()
}

/// What `about` says of the property `name`, as Markdown; nothing when that is only its name.
pub fn describe(name: &str, about: &About, writing: &dyn Writing) -> Option<String> {
    let types = about.types.join(" | ");
    let mut parts = vec![if types.is_empty() {
        format!("`{name}`")
    } else {
        format!("`{name}`: {types}")
    }];
    parts.extend(documentation(about));
    let listed: Vec<String> = about
        .values
        .iter()
        .filter_map(|(value, told)| {
            let value = format!("- `{}`", writing.value(value)?);
            Some(match told {
                Some(told) => format!("{value}: {told}"),
                None => value,
            })
        })
        .collect();
    if !listed.is_empty() {
        parts.push(listed.join("\n"));
    }
    (parts.len() > 1 || !types.is_empty()).then(|| parts.join("\n\n"))
}

#[cfg(test)]
#[path = "suggest_test.rs"]
mod tests;
