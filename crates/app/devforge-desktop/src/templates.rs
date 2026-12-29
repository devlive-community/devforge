//! Live templates: an abbreviation typed in a file (`sout`, `fori`) that expands into code
//! with fields to fill in.
//!
//! A plugin contributes a set of templates for some files to [`TEMPLATE_POINT`]:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.liveTemplate"]]
//! id = "sample"
//! extensions = [".sample"]
//! impl = "templates"          # optional: the code that says which contexts apply
//!
//! [[extensions."org.devlive.devforge.platform.liveTemplate".templates]]
//! abbreviation = "fori"
//! description = "sample.template.fori"   # a message of the plugin
//! body = "for (int $INDEX$ = 0; $INDEX$ < $LIMIT$; $INDEX$++) {\n\t$END$\n}"
//! contexts = ["statement"]
//! defaults = { INDEX = "i", LIMIT = "n" }
//! ```
//!
//! In `body`, `$NAME$` is a field (every `$NAME$` of one name is the same field, filled from
//! `defaults` at first), `$END$` is where the cursor ends, and `$$` is a `$`. A tab after a
//! line break indents by one level more than the line the template starts on.
//!
//! A template with `$SELECTION$` surrounds code: it is not typed but chosen for the code
//! selected (Edit > Surround With), which takes that place. For it `templateContexts` also gets
//! `end`, where the selection ends, and answers the contexts the whole selection is, so that
//! half a statement is never wrapped.
//!
//! The user's own templates are the setting [`CUSTOM`]: they apply anywhere in the files they
//! name, and one takes the place of a plugin's with the same abbreviation.
//!
//! With `impl`, the core calls its `templateContexts` method with `{path, version, text,
//! offset}` (`offset` in bytes, where the abbreviation starts), which answers the contexts
//! that apply there, such as `["statement"]`, or `[]` where no template applies (inside a
//! comment). A template applies where one of its `contexts` does, or anywhere when it names
//! none; a set without `impl` has its templates apply anywhere in its files.
//!
//! The page asks `templates/at` (`{id, offset, exact}`, `offset` in UTF-16) for the templates
//! whose abbreviation starts with the word before `offset` (or is that word, when `exact`),
//! and `templates/abbreviations` (`{id}`) for every abbreviation of the document's file;
//! `templates/surround` (`{id, from, to}`, the line of `from` when nothing is selected) for the
//! templates that can surround the selection, with it in them.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

use devforge_base::path::file_name_is;
use devforge_base::{Error, PluginId, Result};
use devforge_core::{DocumentId, DocumentSnapshot};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::documents::Documents;
use crate::language_services::{byte_offset, utf16_offset};
use crate::sessions::{from_value, to_value};
use crate::structure::Caller;

/// The platform's extension point for live templates.
pub const TEMPLATE_POINT: &str = "org.devlive.devforge.platform.liveTemplate";
/// The method that says which contexts apply at an offset.
pub const CONTEXTS: &str = "templateContexts";
/// The setting with the user's own templates: `[{abbreviation, description, body, extensions}]`.
pub const CUSTOM: &str = "templates.custom";

/// A template as a manifest gives it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Template {
    pub abbreviation: String,
    /// A message of the plugin.
    pub description: String,
    /// The code, with its fields.
    pub body: String,
    #[serde(default)]
    pub contexts: Vec<String>,
    #[serde(default)]
    pub defaults: BTreeMap<String, String>,
}

/// The templates one contribution gives for some files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateSet {
    pub plugin: PluginId,
    /// The code that says which contexts apply, if any.
    pub implementation: Option<String>,
    /// File name endings, matched ignoring case.
    pub extensions: Vec<String>,
    /// Whole file names, matched ignoring case.
    pub filenames: Vec<String>,
    pub templates: Vec<Template>,
}

#[derive(Debug, Deserialize)]
struct SetPayload {
    #[serde(rename = "impl", default)]
    implementation: Option<String>,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    filenames: Vec<String>,
    #[serde(default)]
    templates: Vec<Template>,
}

/// A contribution of `plugin` to [`TEMPLATE_POINT`]; refused when a template has no
/// abbreviation of letters and digits or its body does not parse.
pub fn template_set(plugin: &PluginId, payload: &Value) -> Result<TemplateSet> {
    let invalid = |reason: String| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", TEMPLATE_POINT)
            .with("reason", reason)
    };
    let parsed: SetPayload =
        serde_json::from_value(payload.clone()).map_err(|e| invalid(e.to_string()))?;
    for template in &parsed.templates {
        let word = &template.abbreviation;
        if word.is_empty() || !word.chars().all(is_word) {
            return Err(invalid(format!("abbreviation `{word}`")));
        }
        if parts(&template.body).is_none() {
            return Err(invalid(format!("body of `{word}`")));
        }
    }
    Ok(TemplateSet {
        plugin: plugin.clone(),
        implementation: parsed.implementation,
        extensions: parsed.extensions,
        filenames: parsed.filenames,
        templates: parsed.templates,
    })
}

/// A template the user wrote.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct CustomTemplate {
    abbreviation: String,
    /// The user's words, not a message.
    #[serde(default)]
    description: String,
    body: String,
    #[serde(default)]
    extensions: Vec<String>,
}

/// The user's templates in `value` for the file `name` (in lower case); those that do not read
/// are left out.
fn custom_for(value: &Value, name: &str) -> Vec<Template> {
    let Some(all) = value.as_array() else {
        return Vec::new();
    };
    all.iter()
        .filter_map(|one| serde_json::from_value::<CustomTemplate>(one.clone()).ok())
        .filter(|t| {
            !t.abbreviation.is_empty()
                && t.abbreviation.chars().all(is_word)
                && parts(&t.body).is_some()
                && ends_with_one_of(name, &t.extensions)
        })
        .map(|t| Template {
            abbreviation: t.abbreviation,
            description: t.description,
            body: t.body,
            contexts: Vec::new(),
            defaults: BTreeMap::new(),
        })
        .collect()
}

/// Whether the file `name` (in lower case) ends with one of `extensions` and is more than it.
fn ends_with_one_of(name: &str, extensions: &[String]) -> bool {
    extensions.iter().any(|e| {
        let e = e.to_lowercase();
        !e.is_empty() && name.ends_with(&e) && name.len() > e.len()
    })
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A piece of a template's text.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part<'a> {
    Text(&'a str),
    Field(&'a str),
    End,
    Selection,
}

/// The pieces of `text`; `None` when a `$` opens a field it does not close, or a field's name
/// is not a name.
fn parts(text: &str) -> Option<Vec<Part<'_>>> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        if at > 0 {
            found.push(Part::Text(&rest[..at]));
        }
        let after = &rest[at + 1..];
        let close = after.find('$')?;
        let name = &after[..close];
        if name.is_empty() {
            found.push(Part::Text("$"));
        } else if name == "END" {
            found.push(Part::End);
        } else if name == "SELECTION" {
            found.push(Part::Selection);
        } else if name.chars().all(is_word) {
            found.push(Part::Field(name));
        } else {
            return None;
        }
        rest = &after[close + 1..];
    }
    if !rest.is_empty() {
        found.push(Part::Text(rest));
    }
    Some(found)
}

/// Whether `template` surrounds a selection.
fn surrounds(template: &Template) -> bool {
    parts(&template.body).is_some_and(|parts| parts.contains(&Part::Selection))
}

/// `selected` as it goes in a template after `before`: without the indentation its lines after
/// the first share, and with the tabs `before`'s last line starts with, which the editor turns
/// into the indentation there.
fn indented(selected: &str, before: &str) -> String {
    let line = before.rsplit('\n').next().unwrap_or_default();
    let tabs = &line[..line.len() - line.trim_start_matches('\t').len()];
    let mut lines = selected.lines();
    let mut out = lines.next().unwrap_or_default().to_owned();
    let rest: Vec<&str> = lines.collect();
    let blank = |line: &&str| line.trim().is_empty();
    let indent = |line: &&str| line.len() - line.trim_start().len();
    let shared = rest.iter().filter(|l| !blank(l)).map(indent).min();
    for line in &rest {
        out.push('\n');
        if !blank(line) {
            out.push_str(tabs);
            out.push_str(line.get(shared.unwrap_or(0)..).unwrap_or(line));
        }
    }
    out
}

/// `template` as the editor's snippet text: `${1:default}` for each field in the order they
/// come, the same number for one name, and `${0}` where the cursor ends (the end, unless the
/// template says), and `selected` where the template surrounds it.
pub fn snippet(template: &Template, selected: &str) -> String {
    let Some(parts) = parts(&template.body) else {
        return String::new();
    };
    let mut numbers: HashMap<&str, usize> = HashMap::new();
    let mut out = String::new();
    let mut ended = false;
    // Text is escaped a run at a time, as `$$` and a `{` after it are two parts.
    let mut text = String::new();
    for part in parts {
        if let Part::Text(piece) = part {
            text.push_str(piece);
            continue;
        }
        if part == Part::Selection {
            let before = format!("{out}{text}");
            text.push_str(&indented(selected, &before));
            continue;
        }
        out.push_str(&escape_text(&std::mem::take(&mut text)));
        match part {
            Part::Text(_) | Part::Selection => {}
            Part::Field(name) => {
                let next = numbers.len() + 1;
                let number = *numbers.entry(name).or_insert(next);
                let default = template.defaults.get(name).map_or("", String::as_str);
                out.push_str(&format!("${{{number}:{}}}", escape_default(default)));
            }
            Part::End => {
                out.push_str("${0}");
                ended = true;
            }
        }
    }
    out.push_str(&escape_text(&text));
    if !ended {
        out.push_str("${0}");
    }
    out
}

/// Text the snippet keeps as it is: a `{` after `$` or `#` would open a field, and a brace
/// after a backslash would lose the backslash, so both get one more.
fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous = None;
    for c in text.chars() {
        let opens_field = c == '{' && matches!(previous, Some('$' | '#'));
        let after_backslash = matches!(c, '{' | '}') && previous == Some('\\');
        if opens_field || after_backslash {
            out.push('\\');
        }
        out.push(c);
        previous = Some(c);
    }
    out
}

/// A field's default, which may hold no brace.
fn escape_default(text: &str) -> String {
    text.replace(['{', '}'], "")
}

/// A template that applies at an offset, as the page gets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateItem {
    pub abbreviation: String,
    /// A message of `plugin`, or the user's own words without one.
    pub description: String,
    pub plugin: Option<PluginId>,
    /// The editor's snippet text.
    pub snippet: String,
}

/// What `templates/at` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplatesAt {
    pub version: u64,
    /// The word the templates replace, in UTF-16.
    pub from: usize,
    pub to: usize,
    pub items: Vec<TemplateItem>,
}

#[derive(Default)]
pub struct Templates {
    sets: RwLock<Vec<TemplateSet>>,
    caller: OnceLock<Box<Caller>>,
    /// The value of the setting [`CUSTOM`].
    custom: OnceLock<Box<dyn Fn() -> Value + Send + Sync>>,
}

impl std::fmt::Debug for Templates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Templates")
            .field("sets", &self.sets)
            .finish_non_exhaustive()
    }
}

impl Templates {
    /// How contexts code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    /// Where the user's own templates are read; set once.
    pub fn set_custom(&self, custom: impl Fn() -> Value + Send + Sync + 'static) {
        let _ = self.custom.set(Box::new(custom));
    }

    /// The user's own templates for the file at `path`.
    fn custom_for(&self, path: &Path) -> Vec<Template> {
        let (Some(custom), Some(name)) = (self.custom.get(), path.file_name()) else {
            return Vec::new();
        };
        custom_for(&custom(), &name.to_string_lossy().to_lowercase())
    }

    pub fn add(&self, set: TemplateSet) {
        self.sets
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(set);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.sets
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|s| &s.plugin != plugin);
    }

    /// The template sets for the file at `path`.
    pub fn sets_for(&self, path: &Path) -> Vec<TemplateSet> {
        let path = &*devforge_base::path::treated(path);
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
            return Vec::new();
        };
        self.sets
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|set| {
                set.filenames.iter().any(|f| file_name_is(f, &name))
                    || ends_with_one_of(&name, &set.extensions)
            })
            .cloned()
            .collect()
    }

    /// The abbreviations of the templates for document `id`'s file.
    pub fn abbreviations(&self, documents: &Documents, id: DocumentId) -> Result<Vec<String>> {
        let snapshot = documents
            .manager()
            .snapshot(id)
            .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
        let path = local_path(&snapshot);
        let mut found: Vec<String> = self
            .sets_for(&path)
            .into_iter()
            .flat_map(|set| set.templates)
            .chain(self.custom_for(&path))
            .filter(|t| !surrounds(t))
            .map(|t| t.abbreviation)
            .collect();
        found.sort();
        found.dedup();
        Ok(found)
    }

    /// The templates that apply at the UTF-16 `offset` of document `id` whose abbreviation
    /// starts with the word before it, or is that word when `exact`.
    pub fn at(
        &self,
        documents: &Documents,
        id: DocumentId,
        offset: usize,
        exact: bool,
    ) -> Result<TemplatesAt> {
        let snapshot = documents
            .manager()
            .snapshot(id)
            .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
        let text = snapshot.text.to_string();
        let path = local_path(&snapshot);
        let end = byte_offset(&text, offset);
        let start = word_start(&text, end);
        let none = |from: usize| TemplatesAt {
            version: snapshot.version,
            from,
            to: offset,
            items: Vec::new(),
        };
        let from = utf16_offset(&text, start).unwrap_or(offset);
        let word = &text[start..end];
        // A word after a `.` is a member, not an abbreviation.
        if word.is_empty() || text[..start].ends_with('.') {
            return Ok(none(from));
        }
        let lower = word.to_lowercase();
        let items = self.applying(
            &path,
            &json!({
                "path": path.display().to_string(),
                "version": snapshot.version,
                "text": text,
                "offset": start,
            }),
            "",
            |t| {
                !surrounds(t)
                    && if exact {
                        t.abbreviation == word
                    } else {
                        t.abbreviation.to_lowercase().starts_with(&lower)
                    }
            },
        )?;
        Ok(TemplatesAt {
            version: snapshot.version,
            from,
            to: offset,
            items,
        })
    }

    /// The templates that can surround the UTF-16 range `from..to` of document `id` (the line
    /// of `from` when it is empty), with it in them.
    pub fn surround(
        &self,
        documents: &Documents,
        id: DocumentId,
        from: usize,
        to: usize,
    ) -> Result<TemplatesAt> {
        let snapshot = documents
            .manager()
            .snapshot(id)
            .ok_or_else(|| Error::new("document.unknown").with("document", id.to_string()))?;
        let text = snapshot.text.to_string();
        let path = local_path(&snapshot);
        let (mut start, mut end) = (byte_offset(&text, from), byte_offset(&text, to));
        if start == end {
            start = text[..start].rfind('\n').map_or(0, |at| at + 1);
            end += text[end..].find('\n').unwrap_or(text.len() - end);
        }
        let chosen = &text[start..end];
        start += chosen.len() - chosen.trim_start().len();
        let selected = chosen.trim();
        end = start + selected.len();
        let items = if selected.is_empty() {
            Vec::new()
        } else {
            self.applying(
                &path,
                &json!({
                    "path": path.display().to_string(),
                    "version": snapshot.version,
                    "text": text,
                    "offset": start,
                    "end": end,
                }),
                selected,
                surrounds,
            )?
        };
        Ok(TemplatesAt {
            version: snapshot.version,
            from: utf16_offset(&text, start).unwrap_or(from),
            to: utf16_offset(&text, end).unwrap_or(to),
            items,
        })
    }

    /// The templates for the file at `path` that `wanted` takes and whose contexts apply, as
    /// the plugins answer `args`; the user's own first.
    fn applying(
        &self,
        path: &Path,
        args: &Value,
        selected: &str,
        wanted: impl Fn(&Template) -> bool,
    ) -> Result<Vec<TemplateItem>> {
        let item = |template: &Template, plugin: Option<&PluginId>| TemplateItem {
            abbreviation: template.abbreviation.clone(),
            description: template.description.clone(),
            plugin: plugin.cloned(),
            snippet: snippet(template, selected),
        };
        let custom = self.custom_for(path);
        let mut items: Vec<TemplateItem> = custom
            .iter()
            .filter(|t| wanted(t))
            .map(|t| item(t, None))
            .collect();
        for set in self.sets_for(path) {
            let candidates: Vec<&Template> = set
                .templates
                .iter()
                .filter(|t| wanted(t) && !custom.iter().any(|c| c.abbreviation == t.abbreviation))
                .collect();
            if candidates.is_empty() {
                continue;
            }
            let contexts = match &set.implementation {
                Some(implementation) => {
                    let caller = self
                        .caller
                        .get()
                        .ok_or_else(|| Error::new("templates.unavailable"))?;
                    let answer = caller(&set.plugin, implementation, CONTEXTS, args)?;
                    let contexts: Vec<String> = match answer {
                        Value::Null => Vec::new(),
                        answer => serde_json::from_value(answer).map_err(|e| {
                            Error::new("templates.answer-invalid")
                                .with("plugin", set.plugin.as_str())
                                .with("reason", e.to_string())
                        })?,
                    };
                    Some(contexts)
                }
                None => None,
            };
            for template in candidates {
                let applies = match &contexts {
                    None => true,
                    Some(here) => {
                        !here.is_empty()
                            && (template.contexts.is_empty()
                                || template.contexts.iter().any(|c| here.contains(c)))
                    }
                };
                if applies {
                    items.push(item(template, Some(&set.plugin)));
                }
            }
        }
        Ok(items)
    }

    /// Adds the `templates/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, documents: &Arc<Documents>, router: &mut Router) -> Result<()> {
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("templates/at", move |params, _context| {
            let params: AtParams = from_value(params)?;
            to_value(&this.at(&docs, params.id, params.offset, params.exact)?)
        })?;
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("templates/surround", move |params, _context| {
            let params: RangeParams = from_value(params)?;
            to_value(&this.surround(&docs, params.id, params.from, params.to)?)
        })?;
        let (this, docs) = (Arc::clone(self), Arc::clone(documents));
        router.request("templates/abbreviations", move |params, _context| {
            let params: IdParams = from_value(params)?;
            to_value(&this.abbreviations(&docs, params.id)?)
        })?;
        Ok(())
    }
}

fn local_path(snapshot: &DocumentSnapshot) -> std::path::PathBuf {
    snapshot
        .path
        .to_local()
        .unwrap_or_else(|| Path::new(snapshot.path.path()).to_path_buf())
}

/// Where the word ending at byte `end` of `text` starts.
fn word_start(text: &str, end: usize) -> usize {
    text[..end]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(end, |(at, _)| at)
}

#[derive(Debug, Deserialize)]
struct AtParams {
    id: DocumentId,
    offset: usize,
    #[serde(default)]
    exact: bool,
}

#[derive(Debug, Deserialize)]
struct RangeParams {
    id: DocumentId,
    from: usize,
    to: usize,
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: DocumentId,
}

#[cfg(test)]
#[path = "templates_test.rs"]
mod tests;
