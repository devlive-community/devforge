//! The Shell plugin's code: what the editor shows of shell scripts (see [`scan`],
//! [`structure`]) and of `.env` files (see [`dotenv`]), what it completes and leads to (see
//! [`service`]), what ShellCheck finds (see [`check`]), and how a script is run (see [`run`]).

pub mod check;
pub mod dotenv;
pub mod run;
pub mod scan;
pub mod service;
pub mod structure;
pub mod words;

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::dotenv::Beside;
use crate::scan::Span;

/// A larger file is no list of variables.
const MAX_BYTES: u64 = 1024 * 1024;

/// The Shell plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct ShellPlugin;

#[derive(Debug, Deserialize)]
struct Args {
    #[serde(default)]
    path: PathBuf,
    text: String,
    #[serde(default)]
    offset: usize,
}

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
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

impl Plugin for ShellPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("shell", _) => answer(None, method, args),
            ("dotenv", "analyze") => answer(Some(&[]), method, args),
            ("dotenv", _) => {
                let others = args["path"]
                    .as_str()
                    .map(|path| beside(cx, Path::new(path)));
                answer(Some(&others.unwrap_or_default()), method, args)
            }
            ("shellcheck", "check") => {
                let SourceArgs { path, .. } = parse(args)?;
                check::check(&path)
            }
            ("script", "launch") => {
                let LaunchArgs {
                    project,
                    configuration,
                } = parse(args)?;
                run::launch(&project, &configuration.options, &run::on_path)
            }
            ("script", "produce") => {
                let SourceArgs { project, path, .. } = parse(args)?;
                Ok(run::produce(&project, &path).unwrap_or(Value::Null))
            }
            ("script", "places") => {
                let SourceArgs { path, text, .. } = parse(args)?;
                Ok(json!({ "places": run::places(&path, &text) }))
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

/// The other files of variables in the folder of the one at `path`, as editors have them.
fn beside(cx: &Cx, path: &Path) -> Vec<Beside> {
    let folder = path.parent().map(std::fs::read_dir);
    let entries = folder.into_iter().flatten().flatten().flatten();
    let is_one = |entry: &std::fs::DirEntry| {
        let small = entry
            .metadata()
            .is_ok_and(|data| data.is_file() && data.len() <= MAX_BYTES);
        small && dotenv::is_env(&entry.file_name().to_string_lossy())
    };
    let mut paths: Vec<PathBuf> = entries.filter(is_one).map(|entry| entry.path()).collect();
    paths.retain(|other| other != path);
    paths.sort();
    let read = |path: PathBuf| {
        let open = cx.host().editor_text(&path).ok().flatten();
        let text = open.or_else(|| std::fs::read_to_string(&path).ok())?;
        Some(Beside { path, text })
    };
    paths.into_iter().filter_map(read).collect()
}

/// Answers `method` of the structure provider or the language service: about a script, or about
/// a file of variables with the `others` in its folder.
pub fn answer(others: Option<&[Beside]>, method: &str, args: Value) -> Result<Value> {
    let dotenv = others.is_some();
    let others = others.unwrap_or_default();
    let Args { path, text, offset } = parse(args)?;
    let place = |span: Span| json!({ "path": path, "start": span.start, "end": span.end });
    let places = |spans: Vec<Span>| spans.into_iter().map(place).collect::<Value>();
    let and_elsewhere = |spans: Vec<Span>, used: bool| {
        let other = |(path, span): (&Path, Span)| json!({ "path": path, "start": span.start, "end": span.end });
        let others = dotenv::elsewhere(&text, offset, others, used).into_iter();
        spans
            .into_iter()
            .map(place)
            .chain(others.map(other))
            .collect::<Value>()
    };
    Ok(match method {
        "analyze" => {
            let structure = if dotenv {
                dotenv::analyze(&text)
            } else {
                structure::analyze(&text, words::is_zsh(&path, &text))
            };
            serde_json::to_value(structure)
                .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))?
        }
        "completion" if dotenv => json!({ "items": dotenv::complete(&text, offset, others) }),
        "completion" => {
            json!({ "items": service::complete(&text, offset, &service::programs), "incomplete": true })
        }
        "definition" if dotenv => match dotenv::definition(&text, offset) {
            Some(span) => places(vec![span]),
            None => and_elsewhere(Vec::new(), false),
        },
        "definition" => places(service::definition(&text, offset).into_iter().collect()),
        "references" if dotenv => and_elsewhere(dotenv::references(&text, offset), true),
        "references" => places(service::references(&text, offset)),
        "hover" if dotenv => Value::Null,
        "hover" => service::hover(&text, offset).map_or(Value::Null, |(markdown, span)| {
            json!({ "markdown": markdown, "start": span.start, "end": span.end })
        }),
        _ => return Err(Error::new("plugin.extension.unsupported").with("method", method)),
    })
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
