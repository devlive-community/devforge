//! Everywhere a table, column or alias is named in the project's scripts, and giving it another
//! name there.
//!
//! SQL inside files of other languages is not looked through: when asked for mentions too, a
//! rename offers each place that says the name in Java, Kotlin and XML files, as text for the
//! user to look over.

use std::borrow::Cow;
use std::path::Path;

use devforge_sql_ide::{
    Catalog, Dialect, Named, Symbol, Usage, is_called, mentions, renamed, symbol, usages, words,
};
use serde_json::{Value, json};

use crate::Texts;
use crate::project::{hosts, read};

/// The most files a rename offers mentions in.
const MAX_MENTIONING: usize = 500;

/// A place in a script, and what the project's scripts create.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    pub path: &'a Path,
    pub text: &'a str,
    pub offset: usize,
    pub dialect: Option<Dialect>,
    pub catalog: &'a Catalog,
    pub unsaved: &'a Texts,
}

fn conflict(severity: &str, key: &str, params: Value, at: Option<(&Path, &Named)>) -> Value {
    let mut conflict = json!({ "severity": severity, "key": key, "params": params });
    if let Some((path, name)) = at {
        conflict["path"] = json!(path);
        conflict["start"] = json!(name.span.start);
        conflict["end"] = json!(name.span.end);
    }
    conflict
}

/// Whether the script at `path` is one a tool runs once and remembers: `V2__add_age.sql`, or
/// any in a folder of migrations.
fn is_migration(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let versioned = name.starts_with(['V', 'U', 'R', 'B']) && name.contains("__");
    versioned
        || path.parent().is_some_and(|folder| {
            folder.components().any(|part| {
                let part = part.as_os_str().to_string_lossy().to_lowercase();
                matches!(part.as_str(), "migration" | "migrations" | "migrate")
            })
        })
}

impl Asked<'_> {
    fn symbol(&self) -> Option<(Symbol, Named)> {
        symbol(self.text, self.dialect, self.offset, self.catalog)
    }

    /// The text of the file at `path`, as the editor has it if it is open.
    fn text_of(&self, path: &Path) -> Option<Cow<'_, str>> {
        if path == self.path {
            return Some(Cow::Borrowed(self.text));
        }
        match self.unsaved.get(path) {
            Some(text) => Some(Cow::Borrowed(text)),
            None => read(path).map(Cow::Owned),
        }
    }

    /// The scripts that name `symbol`, with where.
    fn usages(&self, symbol: &Symbol) -> Vec<(&Path, Vec<Usage>)> {
        let mut found = Vec::new();
        for script in &self.catalog.scripts {
            let path = script.path.as_path();
            if matches!(symbol, Symbol::Here { .. }) && path != self.path {
                continue;
            }
            let Some(text) = self.text_of(path) else {
                continue;
            };
            let places = usages(&text, self.dialect, symbol, self.catalog);
            if !places.is_empty() {
                found.push((path, places));
            }
        }
        found
    }

    /// `[{path, start, end}]`, the declaration among them.
    pub fn references(&self) -> Value {
        let Some((symbol, _)) = self.symbol() else {
            return json!([]);
        };
        let mut found = Vec::new();
        for (path, places) in self.usages(&symbol) {
            for Usage { name, .. } in places {
                found.push(json!({ "path": path, "start": name.span.start, "end": name.span.end }));
            }
        }
        Value::Array(found)
    }

    /// Whether the scripts say what `symbol` is.
    fn is_declared(&self, symbol: &Symbol) -> bool {
        match symbol {
            Symbol::Table { schema, name } => {
                self.catalog.named(schema.as_deref(), name).next().is_some()
            }
            _ => true,
        }
    }

    /// `{start, end, name, textOccurrences}`, `{problem}` or null.
    pub fn prepare_rename(&self) -> Value {
        let Some((symbol, at)) = self.symbol() else {
            return Value::Null;
        };
        if !self.is_declared(&symbol) {
            return json!({ "problem": "rename.not-in-scripts" });
        }
        // Without its quotes.
        let quote = usize::from(at.raw != at.name);
        json!({
            "start": at.span.start + quote,
            "end": at.span.end - quote,
            "name": at.name,
            "textOccurrences": !matches!(symbol, Symbol::Here { .. }),
        })
    }

    /// The change set that names what is here `name`; `{problem}` or null. With `mentioned` the
    /// project whose files are looked through for the old name as text.
    pub fn rename(&self, name: &str, mentioned: Option<&Path>) -> Value {
        let Some((symbol, _)) = self.symbol() else {
            return Value::Null;
        };
        if !self.is_declared(&symbol) {
            return json!({ "problem": "rename.not-in-scripts" });
        }
        let old = symbol.name();
        let mut changes = Vec::new();
        let mut conflicts = self.taken(&symbol, name);
        for (path, places) in self.usages(&symbol) {
            let mut edits = Vec::new();
            for Usage { name: at, shared } in &places {
                let Some(text) = renamed(at, name) else {
                    return json!({ "problem": "rename.invalid-name" });
                };
                if *shared {
                    let params = json!({ "name": old });
                    conflicts.push(conflict(
                        "warning",
                        "rename.shared",
                        params,
                        Some((path, at)),
                    ));
                }
                edits.push(json!({
                    "start": at.span.start,
                    "end": at.span.end,
                    "old": at.raw,
                    "text": text,
                    "category": "code",
                }));
            }
            if is_migration(path) && !matches!(symbol, Symbol::Here { .. }) {
                let file = path.file_name().unwrap_or_default().to_string_lossy();
                let params = json!({ "file": file });
                conflicts.push(conflict(
                    "warning",
                    "rename.migration",
                    params,
                    Some((path, &places[0].name)),
                ));
            }
            changes.push((path.to_path_buf(), edits));
        }
        if let Some(root) = mentioned.filter(|_| !matches!(symbol, Symbol::Here { .. })) {
            self.mentions(root, &symbol, name, &mut changes);
        }
        let changes: Vec<Value> = changes
            .into_iter()
            .map(|(path, edits)| json!({ "path": path, "kind": "edit", "edits": edits }))
            .collect();
        json!({
            "title": "rename.title",
            "titleParams": { "from": old, "to": name },
            "changes": changes,
            "conflicts": conflicts,
        })
    }

    /// What is called `name` already.
    fn taken(&self, symbol: &Symbol, name: &str) -> Vec<Value> {
        if symbol.name().to_lowercase() == name.to_lowercase() {
            return Vec::new();
        }
        match symbol {
            Symbol::Table { schema, .. } => self
                .catalog
                .named(schema.as_deref(), name)
                .next()
                .map(|(path, table)| {
                    let params = json!({ "name": name });
                    conflict(
                        "error",
                        "rename.table-exists",
                        params,
                        Some((path, &table.name)),
                    )
                })
                .into_iter()
                .collect(),
            Symbol::Column { schema, table, .. } => self
                .catalog
                .columns(schema.as_deref(), table)
                .into_iter()
                .find(|(_, column)| column.name.is(name))
                .map(|(path, column)| {
                    let params = json!({ "table": table, "name": name });
                    conflict(
                        "error",
                        "rename.column-exists",
                        params,
                        Some((path, &column.name)),
                    )
                })
                .into_iter()
                .collect(),
            Symbol::Here { span, .. } => {
                let called = is_called(self.text, self.dialect, *span, name, self.catalog);
                called
                    .then(|| {
                        let params = json!({ "name": name });
                        conflict("error", "rename.alias-exists", params, None)
                    })
                    .into_iter()
                    .collect()
            }
        }
    }

    /// Adds the places that say the old name in comments of scripts and in files that may hold
    /// SQL; for a column, whose name is often a common word, only in those that say its table's.
    fn mentions(
        &self,
        root: &Path,
        symbol: &Symbol,
        name: &str,
        changes: &mut Vec<(std::path::PathBuf, Vec<Value>)>,
    ) {
        let old = symbol.name();
        let table = match symbol {
            Symbol::Column { table, .. } => Some(table.as_str()),
            _ => None,
        };
        let edit = |at: devforge_sql_ide::Span, category: &str| json!({ "start": at.start, "end": at.end, "old": old, "text": name, "category": category });
        for script in &self.catalog.scripts {
            let Some(text) = self.text_of(&script.path).filter(|t| t.contains(old)) else {
                continue;
            };
            let edits: Vec<Value> = mentions(&text, self.dialect, old)
                .into_iter()
                .map(|at| edit(at, "comment"))
                .collect();
            if edits.is_empty() {
                continue;
            }
            match changes.iter_mut().find(|(path, _)| *path == script.path) {
                Some((_, known)) => {
                    known.extend(edits);
                    known.sort_by_key(|e| e["start"].as_u64());
                }
                None => changes.push((script.path.clone(), edits)),
            }
        }
        let mut files = 0;
        for path in hosts(root) {
            let Some(text) = self
                .text_of(&path)
                .filter(|text| table.is_none_or(|table| !words(text, table).is_empty()))
            else {
                continue;
            };
            let edits: Vec<Value> = words(&text, old)
                .into_iter()
                .map(|at| edit(at, "text"))
                .collect();
            if !edits.is_empty() {
                changes.push((path, edits));
                files += 1;
                if files == MAX_MENTIONING {
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "refactor_test.rs"]
mod tests;
