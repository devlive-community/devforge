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

use std::path::PathBuf;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::scan::Span;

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
        _host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("shell" | "dotenv", _) => answer(implementation == "dotenv", method, args),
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

/// Answers `method` of the structure provider or the language service.
pub fn answer(dotenv: bool, method: &str, args: Value) -> Result<Value> {
    let Args { path, text, offset } = parse(args)?;
    let place = |span: Span| json!({ "path": path, "start": span.start, "end": span.end });
    let places = |spans: Vec<Span>| spans.into_iter().map(place).collect::<Value>();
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
        "completion" if dotenv => json!({ "items": dotenv::complete(&text, offset) }),
        "completion" => {
            json!({ "items": service::complete(&text, offset, &service::programs), "incomplete": true })
        }
        "definition" if dotenv => places(dotenv::definition(&text, offset).into_iter().collect()),
        "definition" => places(service::definition(&text, offset).into_iter().collect()),
        "references" if dotenv => places(dotenv::references(&text, offset)),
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
