//! The SQL plugin's code, for the platform's points:
//!
//! - `languageStructure` (`sql`), whose `analyze` (`{path, version, text}`) answers what the
//!   editor shows of a script from its syntax tree (see [`devforge_sql_ide::analyze`]);
//! - `languageService` (`sql`): `completion`, `definition` and `hover` of tables and columns,
//!   which the scripts of the project create (see [`project::Projects`]), and `references`,
//!   `prepareRename` and `rename` of those and of aliases (see [`refactor`]);
//! - `formatter` (`sql`), whose `format` (`{text}`) answers the script laid out by the plugin's
//!   settings (`{text}`), or why it was not (`{reason}`, a message key).
//!
//! Plugins that depend on this one color and complete SQL of their own through its service (see
//! [`service`]).
//!
//! SQL inside files of other languages comes with `injected: true` (see [`as_sql`]): it is put
//! together from pieces, so its problems are not reported, and its tables are the project's.
//!
//! The setting `sql.dialect` says which database the scripts are for; by default each script
//! tells by what it holds.

pub mod project;
pub mod refactor;
pub mod service;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Indentation, Plugin, Reply, ServiceCall};
use devforge_sql_ide::{
    Case, Dialect, Script, Style, Target, analyze, complete, define, format, hover,
};
use serde_json::{Value, json};

use crate::project::Projects;
use crate::refactor::Asked;

/// The setting naming the database.
const DIALECT: &str = "sql.dialect";
/// The settings of the layout.
const WORDS: &str = "sql.formatWords";
const INDENT: &str = "sql.formatIndentSize";
const WIDTH: &str = "sql.formatLineWidth";

/// Texts of files by path.
pub type Texts = HashMap<PathBuf, String>;

/// The SQL plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct SqlPlugin {
    projects: Projects,
    /// The project each folder asked about is in.
    roots: Mutex<HashMap<PathBuf, PathBuf>>,
}

#[derive(Debug, serde::Deserialize)]
struct Args {
    #[serde(default)]
    path: PathBuf,
    text: String,
    #[serde(default)]
    offset: usize,
    /// Whether the text is inside a file of another language, `path` being `<file>#<n>`.
    #[serde(default)]
    injected: bool,
    #[serde(default, rename = "newName")]
    new_name: String,
    /// Whether to rename mentions outside SQL too.
    #[serde(default, rename = "textOccurrences")]
    text_occurrences: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// SQL as a string of another language writes it, its escapes (`\\n`, `\\"`) as the white space
/// and quotes they stand for. Every place stays where it is.
fn as_sql(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let next = if c == '\\' {
            chars.peek().copied()
        } else {
            None
        };
        match next {
            Some('n' | 'r' | 't' | 's') => out.push_str("  "),
            Some('"') => out.push_str(" \""),
            _ => {
                out.push(c);
                continue;
            }
        }
        chars.next();
    }
    out
}

/// Whether injected text at `path` is in a string of Java.
fn in_java(path: &Path) -> bool {
    path.to_string_lossy()
        .rsplit_once('#')
        .is_some_and(|(host, _)| host.to_ascii_lowercase().ends_with(".java"))
}

impl SqlPlugin {
    /// The open project `path` is in, the nearest, as `opened` says of a folder.
    fn root(&self, path: &Path, opened: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        let folder = path.parent()?;
        if let Some(root) = lock(&self.roots).get(folder) {
            return Some(root.clone());
        }
        let root = folder.ancestors().find(|f| opened(f))?.to_path_buf();
        lock(&self.roots).insert(folder.to_path_buf(), root.clone());
        Some(root)
    }

    /// Answers `method` of the language service. `unsaved` is what the editor has of files that
    /// may differ from the disk.
    pub fn answer(
        &self,
        method: &str,
        args: Value,
        dialect: Option<Dialect>,
        opened: impl Fn(&Path) -> bool,
        unsaved: &Texts,
    ) -> Result<Value> {
        let Args {
            path,
            mut text,
            offset,
            injected,
            new_name,
            text_occurrences,
        } = parsed(args)?;
        if injected {
            text = as_sql(&text);
        }
        let root = self.root(&path, opened);
        let mut catalog = self
            .projects
            .catalog(root.as_deref(), &path, &text, dialect);
        for script in catalog.scripts.iter_mut().skip(1) {
            if let Some(text) = unsaved.get(&script.path) {
                *script = Arc::new(Script::read(&script.path, text, dialect));
            }
        }
        let asked = Asked {
            unsaved,
            path: &path,
            text: &text,
            offset,
            dialect,
            catalog: &catalog,
        };
        Ok(match method {
            "references" => asked.references(),
            "prepareRename" => asked.prepare_rename(),
            "rename" => asked.rename(
                new_name.trim(),
                root.as_deref().filter(|_| text_occurrences),
            ),
            "completion" => {
                let mut items = complete(&text, dialect, offset, &catalog);
                if injected && in_java(&path) {
                    for item in &mut items {
                        item.insert = item.insert.replace('"', "\\\"");
                    }
                }
                json!({ "items": items })
            }
            "definition" => define(&text, dialect, offset, &catalog)
                .into_iter()
                .map(|Target { path: at, span }| {
                    json!({
                        "path": at.as_ref().unwrap_or(&path),
                        "start": span.start,
                        "end": span.end,
                    })
                })
                .collect(),
            "hover" => match hover(&text, dialect, offset, &catalog) {
                Some((markdown, span)) => {
                    json!({ "markdown": markdown, "start": span.start, "end": span.end })
                }
                None => Value::Null,
            },
            _ => {
                return Err(Error::new("plugin.extension.unsupported").with("method", method));
            }
        })
    }
}

fn parsed<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

/// The texts of the files open in editors that may hold SQL.
fn open_texts(cx: &Cx) -> Texts {
    let mut texts = Texts::new();
    for path in cx.host().open_documents().unwrap_or_default() {
        if project::may_hold_sql(&path)
            && let Ok(Some(text)) = cx.host().editor_text(&path)
        {
            texts.insert(path, text);
        }
    }
    texts
}

/// The database the setting names; none to tell by each script.
fn dialect(cx: &Cx) -> Option<Dialect> {
    let setting = cx.setting(DIALECT).ok().flatten()?;
    Dialect::named(setting.as_str()?)
}

/// The layout the settings ask for.
fn style(cx: &Cx) -> Style {
    let default = Style::default();
    let size = |key: &str, default: usize| {
        cx.setting(key)
            .ok()
            .flatten()
            .and_then(|v| usize::try_from(v.as_u64()?).ok())
            .unwrap_or(default)
    };
    let words = cx.setting(WORDS).ok().flatten();
    Style {
        indent: size(INDENT, default.indent),
        width: size(WIDTH, default.width),
        words: match words.as_ref().and_then(Value::as_str) {
            Some("upper") => Case::Upper,
            Some("lower") => Case::Lower,
            _ => Case::Keep,
        },
    }
}

/// `format` of the formatter point.
fn formatted(args: Value, dialect: Option<Dialect>, style: &Style) -> Result<Value> {
    let Args { text, .. } = parsed(args)?;
    Ok(match format(&text, dialect, style) {
        Ok(text) => json!({ "text": text }),
        Err(reason) => json!({ "reason": reason }),
    })
}

impl Plugin for SqlPlugin {
    fn call_service(&self, _cx: &Cx, call: ServiceCall, reply: Reply) {
        reply.send(service::answer(&call.method, call.args));
    }

    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("sql", "analyze") => {
                let Args { text, injected, .. } = parsed(args)?;
                let structure = if injected {
                    let mut structure = analyze(&as_sql(&text), dialect(cx));
                    structure.diagnostics.clear();
                    structure
                } else {
                    analyze(&text, dialect(cx))
                };
                serde_json::to_value(structure)
                    .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
            }
            ("sql", "format") => {
                let mut style = style(cx);
                style.indent = Indentation::of(&args).size_or(style.indent);
                formatted(args, dialect(cx), &style)
            }
            ("sql", _) => {
                let opened = |folder: &Path| {
                    cx.request("workspace/get", json!({ "project": folder }))
                        .is_ok_and(|project| !project.is_null())
                };
                let unsaved = if matches!(method, "references" | "rename") {
                    open_texts(cx)
                } else {
                    Texts::new()
                };
                self.answer(method, args, dialect(cx), opened, &unsaved)
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
