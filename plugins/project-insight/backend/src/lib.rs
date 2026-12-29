//! The Project Analysis plugin: lines of code by language and folder ([`lines`]), what the
//! dependencies are licensed under ([`licences`]), and the packages that use each other
//! ([`packages`]). It reads files of this computer and sends nothing.
//!
//! The window (`ui/insight/index.js`) calls:
//!
//! - `lines {folder?, again?}` → [`lines::Report`] of that folder, relative to the project,
//!   with `more` when the project has too many files; `again` counts anew;
//! - `licences` → `{items: [licences::Item]}`, and `export {to}` writes them as CSV;
//! - `packages {tests}` → [`packages::Report`], and `places {from, to, tests}` →
//!   `{places: [packages::Place]}`.

pub mod files;
pub mod licences;
pub mod lines;
pub mod packages;

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin, PluginMutex, UiCaller};
use serde::Deserialize;
use serde_json::{Value, json};

/// The counted files of a project, and whether it has more.
#[derive(Debug, Default)]
struct Counted {
    files: Vec<(PathBuf, &'static str, lines::Count)>,
    more: bool,
}

/// The plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct InsightPlugin {
    /// By project, so that going into a folder is at once.
    counted: PluginMutex<HashMap<PathBuf, Arc<Counted>>>,
}

#[derive(Debug, Deserialize)]
struct LinesArgs {
    #[serde(default)]
    folder: PathBuf,
    #[serde(default)]
    again: bool,
}

#[derive(Debug, Deserialize)]
struct ExportArgs {
    to: PathBuf,
}

#[derive(Debug, Deserialize)]
struct PackagesArgs {
    #[serde(default)]
    tests: bool,
}

#[derive(Debug, Deserialize)]
struct PlacesArgs {
    from: String,
    to: String,
    #[serde(default)]
    tests: bool,
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

fn answer(value: &impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(value)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

fn count(project: &Path, check: &dyn Fn() -> Result<()>) -> Result<Counted> {
    let (paths, more) = files::own(project, lines::is_counted, check)?;
    let mut counted = Counted {
        files: Vec::with_capacity(paths.len()),
        more,
    };
    for path in paths {
        check()?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if let Some((language, count)) =
            files::text(&path).and_then(|text| lines::of_file(&name, &text))
        {
            counted.files.push((path, language, count));
        }
    }
    Ok(counted)
}

/// The Java and Kotlin sources of `project`; those of tests only when `tests`.
fn sources(
    project: &Path,
    tests: bool,
    check: &dyn Fn() -> Result<()>,
) -> Result<Vec<packages::Source>> {
    let (paths, _) = files::own(project, packages::is_source, check)?;
    let wanted =
        |path: &PathBuf| tests || !packages::is_test(path.strip_prefix(project).unwrap_or(path));
    let mut found = Vec::new();
    for path in paths.into_iter().filter(wanted) {
        check()?;
        if let Some(text) = files::text(&path) {
            found.push(packages::read(&path, &text));
        }
    }
    Ok(found)
}

/// Where Cargo keeps what it downloads.
fn cargo_home() -> Option<PathBuf> {
    let set = std::env::var_os("CARGO_HOME").map(PathBuf::from);
    let home = || std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    set.or_else(|| Some(PathBuf::from(home()?).join(".cargo")))
}

impl InsightPlugin {
    fn lines(
        &self,
        project: &Path,
        args: &LinesArgs,
        check: &dyn Fn() -> Result<()>,
    ) -> Result<Value> {
        let inside = args
            .folder
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
        if !inside {
            return Err(Error::new("insight.folder-outside"));
        }
        let kept = self
            .counted
            .lock()
            .get(project)
            .cloned()
            .filter(|_| !args.again);
        let counted = match kept {
            Some(kept) => kept,
            None => {
                let counted = Arc::new(count(project, check)?);
                self.counted
                    .lock()
                    .insert(project.to_path_buf(), Arc::clone(&counted));
                counted
            }
        };
        let files = counted
            .files
            .iter()
            .map(|(path, language, count)| (path.as_path(), *language, *count));
        let mut told = answer(&lines::report(&project.join(&args.folder), files))?;
        told["more"] = json!(counted.more);
        Ok(told)
    }
}

fn dependencies(cx: &Cx, project: &Path) -> Result<Vec<licences::Item>> {
    // Without a model only the libraries of build tools are missing.
    let model = cx
        .request("workspace/get", json!({ "project": project }))
        .unwrap_or_default();
    licences::all(project, &model, cargo_home().as_deref(), &|| cx.check())
}

impl Plugin for InsightPlugin {
    fn ui_request(&self, cx: &Cx, caller: &UiCaller, method: &str, params: Value) -> Result<Value> {
        let project = caller
            .project
            .clone()
            .ok_or_else(|| Error::new("insight.no-project"))?;
        let check = || cx.check();
        match method {
            "lines" => self.lines(&project, &parse(params)?, &check),
            "licences" => Ok(json!({ "items": dependencies(cx, &project)? })),
            "export" => {
                let args: ExportArgs = parse(params)?;
                std::fs::write(&args.to, licences::csv(&dependencies(cx, &project)?)).map_err(
                    |error| {
                        Error::new("insight.write-failed")
                            .with("file", args.to.display().to_string())
                            .with("reason", error.to_string())
                    },
                )?;
                Ok(Value::Null)
            }
            "packages" => {
                let args: PackagesArgs = parse(params)?;
                answer(&packages::report(&sources(&project, args.tests, &check)?))
            }
            "places" => {
                let args: PlacesArgs = parse(params)?;
                let sources = sources(&project, args.tests, &check)?;
                Ok(json!({ "places": packages::places(&sources, &args.from, &args.to) }))
            }
            _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
        }
    }
}
