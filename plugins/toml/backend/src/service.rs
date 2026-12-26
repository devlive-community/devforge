//! Completion and hover from a TOML file's schema, and the files its values name.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_json_schema::{
    About, Guide, Instance, Kind as Given, Loader, Settings, Span, Step, glob,
};
use serde_json::{Value as Json, json};

use crate::parse::is_bare_key;
use crate::place::{Place, What, at};
use crate::structure::{Read, Schema, read};
use crate::tree::{follow, property};

/// How many folders one pattern such as `crates/*` may lead to.
const MOST_FOUND: usize = 200;

/// A file that is asked about, and where its schema comes from.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    pub loader: &'a Arc<Loader>,
    pub settings: &'a Settings,
    pub path: &'a Path,
    pub text: &'a str,
    pub offset: usize,
}

impl Asked<'_> {
    /// The place asked about, what the file holds, and what its schema has to say of it.
    fn place(&self) -> Option<(Read, Place)> {
        let read = read(self.text);
        let mut place = at(&read.document, self.offset)?;
        if matches!(
            place.what,
            What::Name {
                header: Some(_),
                ..
            }
        ) {
            place.path = through_arrays(&read.root, place.path);
        }
        Some((read, place))
    }

    fn guide<T>(&self, read: &Read, question: impl Fn(&Guide<'_>) -> T) -> Option<T> {
        let path = self.path.to_string_lossy();
        let schema = Schema::of(self.loader, self.settings, &path, self.text, &read.document)?;
        schema.ask(self.loader, self.settings, |set, url| {
            let guide = Guide::new(set, url);
            let answer = question(&guide);
            (answer, guide.missing())
        })
    }
}

/// The path a header's names mean: one that names an array of tables goes to its last.
fn through_arrays(root: &Instance, path: Vec<Step>) -> Vec<Step> {
    let mut out = Vec::new();
    for step in path {
        out.push(step);
        if let Some(Given::Array(items)) = follow(root, &out).map(|at| &at.kind) {
            out.push(Step::Item(items.len().saturating_sub(1)));
        }
    }
    out
}

/// `name` as a key is written.
fn key(name: &str) -> String {
    if is_bare_key(name) {
        name.to_string()
    } else {
        string(name)
    }
}

/// `text` as a string is written. JSON's escapes are all TOML's too.
fn string(text: &str) -> String {
    Json::String(text.to_string()).to_string()
}

/// `value` as TOML writes it; nothing for `null`, which it has no word for.
fn written(value: &Json) -> Option<String> {
    Some(match value {
        Json::Null => return None,
        Json::Array(items) => {
            let items: Option<Vec<String>> = items.iter().map(written).collect();
            format!("[{}]", items?.join(", "))
        }
        Json::Object(entries) if entries.is_empty() => "{}".to_string(),
        Json::Object(entries) => {
            let one = |(name, value): (&String, &Json)| {
                Some(format!("{} = {}", key(name), written(value)?))
            };
            let entries: Option<Vec<String>> = entries.iter().map(one).collect();
            format!("{{ {} }}", entries?.join(", "))
        }
        _ => value.to_string(),
    })
}

fn only(about: &About, name: &str) -> bool {
    matches!(&about.types[..], [one] if one == name)
}

/// The snippet for the value of a new entry, with the caret where it is to be filled in.
fn blank(about: &About) -> &'static str {
    let listed = !about.values.is_empty();
    if only(about, "string") && !listed {
        "\"${1}\""
    } else if only(about, "array") {
        "[${1}]"
    } else if only(about, "object") {
        "\\{ ${1} \\}"
    } else {
        "${1}"
    }
}

fn documentation(about: &About) -> Option<String> {
    about.description.clone().or_else(|| about.title.clone())
}

fn names(asked: &Asked<'_>, read: &Read, place: &Place) -> Vec<Json> {
    let What::Name { header, followed } = place.what else {
        return Vec::new();
    };
    let members = asked.guide(read, |guide| guide.members(&place.path));
    let here = &asked.text[place.span.start..place.span.end];
    let given = |name: &str| match follow(&read.root, &place.path).map(|at| &at.kind) {
        Some(Given::Object(properties)) => properties
            .iter()
            .any(|p| p.key == name && p.key_span != place.span && header.is_none()),
        _ => false,
    };
    let fits = |about: &About| {
        let wanted = if header == Some(true) {
            "array"
        } else {
            "object"
        };
        header.is_none() || about.types.is_empty() || about.types.iter().any(|t| t == wanted)
    };
    let members = members.unwrap_or_default().into_iter();
    let mut members: Vec<_> = members
        .filter(|member| fits(&member.about) && !given(&member.name))
        .collect();
    // What has to be there first, what is on its way out last.
    members.sort_by_key(|member| (member.about.deprecated, !member.required));
    let item = |member: devforge_json_schema::Member| {
        let name = key(&member.name);
        let quoted = here.starts_with(['"', '\'']);
        let mut item = json!({
            "label": member.name, "kind": "property",
            "start": place.span.start, "end": place.span.end,
            "insert": name, "detail": member.about.types.join(" | "),
            "deprecated": member.about.deprecated,
        });
        if quoted {
            item["insert"] = json!(string(&member.name));
            item["filter"] = json!(string(&member.name));
        }
        if !followed {
            let name = item["insert"].as_str().unwrap_or_default();
            let name = name.replace('{', "\\{").replace('}', "\\}");
            item["insert"] = json!(format!("{name} = {}", blank(&member.about)));
            item["snippet"] = json!(true);
        }
        if let Some(text) = documentation(&member.about) {
            item["documentation"] = json!(text);
        }
        item
    };
    members.into_iter().map(item).collect()
}

fn values(asked: &Asked<'_>, read: &Read, place: &Place) -> Vec<Json> {
    let about = asked.guide(read, |guide| guide.about(&place.path));
    let Some(about) = about.flatten() else {
        return Vec::new();
    };
    let mut listed = about.values.clone();
    if listed.is_empty() && about.types.iter().any(|name| name == "boolean") {
        listed = vec![(json!(true), None), (json!(false), None)];
    }
    if let Some(default) = &about.default
        && !listed.iter().any(|(value, _)| value == default)
        && !matches!(default, Json::Array(_) | Json::Object(_))
    {
        listed.push((default.clone(), None));
    }
    let item = |(value, told): &(Json, Option<String>)| {
        let label = written(value)?;
        let mut item = json!({
            "label": label, "kind": "value",
            "start": place.span.start, "end": place.span.end,
        });
        if let Some(told) = told {
            item["documentation"] = json!(told);
        }
        Some(item)
    };
    listed.iter().filter_map(item).collect()
}

pub fn complete(asked: &Asked<'_>) -> Vec<Json> {
    let Some((read, place)) = asked.place() else {
        return Vec::new();
    };
    match place.what {
        What::Name { .. } => names(asked, &read, &place),
        What::Value => values(asked, &read, &place),
    }
}

/// What the schema says of the name or value there, as Markdown.
pub fn hover(asked: &Asked<'_>) -> Option<(String, Span)> {
    let (read, mut place) = asked.place()?;
    if place.span.start == place.span.end {
        return None;
    }
    if matches!(place.what, What::Name { .. }) {
        let found = follow(&read.root, &place.path)?;
        let Given::Object(properties) = &found.kind else {
            return None;
        };
        // Of a table given in several places the first is the one that is kept.
        let here = &asked.text[place.span.start..place.span.end];
        let named = |name: &str| here == name || here.trim_matches(['"', '\'']) == name;
        let name = properties.iter().find(|p| named(&p.key))?.key.clone();
        place.path.push(Step::Key(name));
    }
    let about = asked.guide(&read, |guide| guide.about(&place.path))??;
    let mut parts = Vec::new();
    let name = place.path.iter().rev().find_map(|step| match step {
        Step::Key(name) => Some(name.clone()),
        Step::Item(_) => None,
    })?;
    let types = about.types.join(" | ");
    parts.push(if types.is_empty() {
        format!("`{name}`")
    } else {
        format!("`{name}`: {types}")
    });
    parts.extend(documentation(&about));
    let listed: Vec<String> = about
        .values
        .iter()
        .filter_map(|(value, told)| {
            let value = format!("- `{}`", written(value)?);
            Some(match told {
                Some(told) => format!("{value}: {told}"),
                None => value,
            })
        })
        .collect();
    if !listed.is_empty() {
        parts.push(listed.join("\n"));
    }
    // A name alone says nothing the file does not.
    (parts.len() > 1 || !types.is_empty()).then(|| (parts.join("\n\n"), place.span))
}

/// The files a value of the file leads to.
pub fn definition(asked: &Asked<'_>) -> Vec<(PathBuf, Span)> {
    let Some((read, place)) = asked.place() else {
        return Vec::new();
    };
    let start = Span::default();
    if place.what != What::Value {
        return of_workspace(asked.path, &place, &read)
            .into_iter()
            .collect();
    }
    let value = follow(&read.root, &place.path).map(|at| &at.kind);
    match value {
        Some(Given::String(text)) => {
            let files = files(asked.path, text).into_iter();
            files.map(|path| (path, start)).collect()
        }
        Some(Given::Bool(true)) => of_workspace(asked.path, &place, &read)
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// The files `text`, a value of the file at `path`, names: one, or those of the folders a
/// pattern such as `crates/*` finds. A folder means the file in it that is called like this
/// one.
fn files(path: &Path, text: &str) -> Vec<PathBuf> {
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Vec::new();
    };
    if text.is_empty() || text.contains("://") || text.contains('\n') {
        return Vec::new();
    }
    let of = |found: PathBuf| {
        let found = plain(&found);
        let inner = found.join(name);
        if found.is_file() {
            Some(found)
        } else {
            (inner.is_file() && inner != path).then_some(inner)
        }
    };
    if !text.contains('*') {
        return of(folder.join(text)).into_iter().collect();
    }
    let mut found = vec![folder.to_path_buf()];
    for part in text.split('/') {
        let mut next = Vec::new();
        for folder in found {
            if !part.contains('*') {
                next.push(folder.join(part));
                continue;
            }
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let name = entry.file_name();
                if next.len() < MOST_FOUND && glob::matches(part, &name.to_string_lossy()) {
                    next.push(entry.path());
                }
            }
        }
        found = next;
    }
    found.sort();
    found.into_iter().filter_map(of).collect()
}

/// `path` without `.` and `..`.
fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

/// Where a workspace gives what `<name>.workspace = true` takes from it: the entry of that name
/// in `[workspace.dependencies]` or `[workspace.package]` of a file of the same name above.
fn of_workspace(path: &Path, place: &Place, read: &Read) -> Option<(PathBuf, Span)> {
    let mut steps = place.path.clone();
    if place.what != What::Value {
        let found = follow(&read.root, &place.path)?;
        let Given::Object(properties) = &found.kind else {
            return None;
        };
        let name = properties.iter().find(|p| p.key_span == place.span)?;
        steps.push(Step::Key(name.key.clone()));
    }
    let workspace = Step::Key("workspace".to_string());
    if steps.last() == Some(&workspace) {
        steps.pop();
    }
    let mut taken = steps.clone();
    taken.push(workspace);
    if !matches!(follow(&read.root, &taken)?.kind, Given::Bool(true)) {
        return None;
    }
    let [.., Step::Key(table), Step::Key(name)] = &steps[..] else {
        return None;
    };
    let section = if table == "package" {
        "package"
    } else {
        "dependencies"
    };
    let wanted = ["workspace", section, name].map(|key| Step::Key(key.to_string()));
    let file = path.file_name()?;
    path.parent()?.ancestors().find_map(|folder| {
        let above = folder.join(file);
        let text = std::fs::read_to_string(&above).ok()?;
        let root = self::read(&text).root;
        let span = property(&root, &wanted)?.key_span;
        Some((above, span))
    })
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
