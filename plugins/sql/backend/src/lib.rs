//! The SQL plugin's code, for the platform's points:
//!
//! - `languageStructure` (`sql`), whose `analyze` (`{path, version, text}`) answers what the
//!   editor shows of a script from its syntax tree (see [`devforge_sql_ide::analyze`]);
//! - `languageService` (`sql`): `completion`, `definition` and `hover` of tables and columns,
//!   which the scripts of the project create (see [`project::Projects`]).
//!
//! Plugins that depend on this one color and complete SQL of their own through its service (see
//! [`service`]).
//!
//! The setting `sql.dialect` says which database the scripts are for; by default each script
//! tells by what it holds.

pub mod project;
pub mod service;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin, Reply, ServiceCall};
use devforge_sql_ide::{Dialect, Target, analyze, complete, define, hover};
use serde_json::{Value, json};

use crate::project::Projects;

/// The setting naming the database.
const DIALECT: &str = "sql.dialect";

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
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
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

    /// Answers `method` of the language service.
    pub fn answer(
        &self,
        method: &str,
        args: Value,
        dialect: Option<Dialect>,
        opened: impl Fn(&Path) -> bool,
    ) -> Result<Value> {
        let Args { path, text, offset } = parsed(args)?;
        let root = self.root(&path, opened);
        let catalog = self
            .projects
            .catalog(root.as_deref(), &path, &text, dialect);
        Ok(match method {
            "completion" => json!({ "items": complete(&text, dialect, offset, &catalog) }),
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

/// The database the setting names; none to tell by each script.
fn dialect(cx: &Cx) -> Option<Dialect> {
    let setting = cx.setting(DIALECT).ok().flatten()?;
    Dialect::named(setting.as_str()?)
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
                let Args { text, .. } = parsed(args)?;
                serde_json::to_value(analyze(&text, dialect(cx)))
                    .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
            }
            ("sql", _) => self.answer(method, args, dialect(cx), |folder| {
                cx.request("workspace/get", json!({ "project": folder }))
                    .is_ok_and(|project| !project.is_null())
            }),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
