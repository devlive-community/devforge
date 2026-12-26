//! The Project Scripts plugin: what the makefiles ([`make`]), justfiles ([`just`]) and
//! `package.json` files ([`package`]) of a project offer to run, in one window and beside their
//! lines, and how the first two are run ([`run`]). What runs a package's script is not known
//! here: the IDE is asked which lines of the file run and to run one, whichever plugin does.
//!
//! The window (`ui/scripts/index.js`) calls `view` → `{files: [{path, file, kind, entries:
//! [{name, line, about?, command?, parameters}], unavailable}], more}` and
//! `run {path, name, arguments?}`; it hears [`CHANGED`] when one of the files was saved.

pub mod just;
pub mod make;
pub mod package;
pub mod run;

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin, UiCaller};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The topic the windows hear on when what they show may be another.
pub const CHANGED: &str = "changed";
const DOCUMENT_SAVED: &str = "platform.document.saved";
/// The files looked for.
const NAMES: &[&str] = &[
    "Makefile",
    "GNUmakefile",
    "justfile",
    ".justfile",
    "package.json",
];
/// The most files shown; a project of more has generated ones.
const MOST_FILES: usize = 200;

/// Something a file offers to run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub name: String,
    /// The line it is on, counted from 0.
    pub line: usize,
    /// What its file says of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    pub parameters: Vec<Parameter>,
    /// Whether the window shows it.
    #[serde(skip)]
    pub listed: bool,
}

/// What a recipe takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Parameter {
    pub name: String,
    pub required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Make,
    Just,
    Package,
}

impl Kind {
    /// What the file at `path` is, by its name.
    pub fn of(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        match name.as_str() {
            "makefile" | "gnumakefile" => Some(Self::Make),
            "justfile" | ".justfile" => Some(Self::Just),
            "package.json" => Some(Self::Package),
            _ => None,
        }
    }

    /// What a file of this kind with the text `text` offers.
    pub fn entries(self, text: &str) -> Vec<Entry> {
        match self {
            Self::Make => make::targets(text),
            Self::Just => just::recipes(text),
            Self::Package => package::scripts(text),
        }
    }
}

/// The Project Scripts plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct ScriptsPlugin;

#[derive(Debug, Deserialize)]
struct LaunchArgs {
    project: PathBuf,
    configuration: Configuration,
}

#[derive(Debug, Deserialize)]
struct Configuration {
    options: run::Options,
}

#[derive(Debug, Deserialize)]
struct SourceArgs {
    project: PathBuf,
    path: PathBuf,
    #[serde(default)]
    text: String,
    #[serde(default)]
    line: usize,
}

#[derive(Debug, Deserialize)]
struct RunArgs {
    path: PathBuf,
    name: String,
    #[serde(default)]
    arguments: Vec<String>,
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("scripts.bad-request").with("reason", e.to_string()))
}

/// The text of the file at `path`, as the editor has it.
fn text_of(cx: &Cx, path: &Path) -> Result<String> {
    if let Ok(Some(text)) = cx.host().editor_text(path) {
        return Ok(text);
    }
    let bytes = std::fs::read(path).map_err(|e| {
        Error::new("scripts.unreadable")
            .with("file", path.display().to_string())
            .with("reason", e.to_string())
    })?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn project_of(caller: &UiCaller) -> Result<PathBuf> {
    let project = caller.project.clone();
    project.ok_or_else(|| Error::new("scripts.no-project"))
}

/// What the window of `caller` shows.
fn view(cx: &Cx, caller: &UiCaller) -> Result<Value> {
    let project = project_of(caller)?;
    let mut paths = cx.host().project_files(&caller.window, NAMES)?;
    // Those of the project itself before those of its folders.
    paths.sort_by_key(|path| (path.components().count(), path.clone()));
    let more = paths.len().saturating_sub(MOST_FILES);
    paths.truncate(MOST_FILES);
    let mut files = Vec::new();
    for path in paths {
        let Some((kind, text)) = Kind::of(&path).zip(text_of(cx, &path).ok()) else {
            continue;
        };
        let mut entries = kind.entries(&text);
        entries.retain(|entry| entry.listed);
        if entries.is_empty() {
            continue;
        }
        let unavailable = kind == Kind::Package
            && cx
                .host()
                .run_places(&caller.window, &path, &text)?
                .is_empty();
        files.push(json!({
            "file": run::relative(&project, &path),
            "path": path,
            "kind": kind,
            "entries": entries,
            "unavailable": unavailable,
        }));
    }
    Ok(json!({ "files": files, "more": more }))
}

/// Runs what `args` name in the window of `caller`.
fn run_entry(cx: &Cx, caller: &UiCaller, args: &RunArgs) -> Result<Value> {
    let gone = || Error::new("scripts.gone").with("name", args.name.clone());
    let project = project_of(caller)?;
    let kind = Kind::of(&args.path).ok_or_else(gone)?;
    let text = text_of(cx, &args.path)?;
    // Where it is now: the file may have changed since it was listed.
    let entries = kind.entries(&text);
    let entry = entries.iter().find(|entry| entry.name == args.name);
    let entry = entry.ok_or_else(gone)?;
    let first = entries.iter().find(|other| other.line == entry.line);
    let alone = first.is_some_and(|first| first.name == entry.name);
    if kind == Kind::Package || (args.arguments.is_empty() && alone) {
        return cx
            .host()
            .run_here(&caller.window, &args.path, &text, entry.line);
    }
    let mut configuration =
        run::configuration(kind, &project, &args.path, entry).ok_or_else(gone)?;
    configuration["type"] = json!(kind);
    configuration["options"]["arguments"] = json!(args.arguments);
    let start = json!({ "window": caller.window, "configuration": configuration });
    cx.host().request("run/start", start)
}

impl Plugin for ScriptsPlugin {
    fn call_extension(
        &self,
        _cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        let unsupported = || {
            Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)
        };
        let kind = match implementation {
            "make" => Kind::Make,
            "just" => Kind::Just,
            _ => return Err(unsupported()),
        };
        match method {
            "launch" => {
                let LaunchArgs {
                    project,
                    configuration,
                } = parse(args)?;
                run::launch(kind, &project, &configuration.options, &run::on_path)
            }
            "produce" => {
                let args: SourceArgs = parse(args)?;
                let made = run::produce(kind, &args.project, &args.path, &args.text, args.line);
                Ok(made.unwrap_or(Value::Null))
            }
            "places" => {
                let args: SourceArgs = parse(args)?;
                let places = run::places(kind, &args.project, &args.path, &args.text);
                Ok(json!({ "places": places }))
            }
            _ => Err(unsupported()),
        }
    }

    fn ui_request(&self, cx: &Cx, caller: &UiCaller, method: &str, params: Value) -> Result<Value> {
        match method {
            "view" => view(cx, caller),
            "run" => run_entry(cx, caller, &parse(params)?),
            _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        let path = event["path"].as_str().map(Path::new);
        if topic == DOCUMENT_SAVED && path.and_then(Kind::of).is_some() {
            // The windows of other projects only look once more.
            let _ = cx.host().emit(None, CHANGED, Value::Null);
        }
    }
}
