//! The Dockerfile plugin's code: what the editor shows of a Dockerfile (`analyze` of the
//! platform's structure point) and `completion`, `definition`, `references` and `hover` of its
//! language service.

pub mod names;
pub mod parse;
pub mod service;
pub mod structure;
pub mod words;

use std::path::PathBuf;

use devforge_base::{Error, Result};
use devforge_ignore::Reach;
use devforge_process_sdk::{Cx, Plugin};
use serde_json::{Value, json};

use crate::parse::Span;
use crate::structure::Structure;

/// The Dockerfile plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct DockerfilePlugin;

#[derive(Debug, serde::Deserialize)]
struct Args {
    #[serde(default)]
    path: PathBuf,
    text: String,
    #[serde(default)]
    offset: usize,
}

impl Plugin for DockerfilePlugin {
    fn call_extension(
        &self,
        _host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("dockerfile", _) => answer(method, args),
            // `.dockerignore`
            ("ignore", "completion") => devforge_ignore::answer(args, Reach::Beside),
            _ => {
                Err(Error::new("plugin.extension.unsupported")
                    .with("implementation", implementation))
            }
        }
    }
}

/// Answers `method` of the structure provider or the language service.
pub fn answer(method: &str, args: Value) -> Result<Value> {
    let Args { path, text, offset } = serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
    // `Dockerfile.dockerignore` lists what a build leaves out.
    let ignores = path.extension().is_some_and(|e| e == "dockerignore");
    let place = |span: Span| json!({ "path": path, "start": span.start, "end": span.end });
    Ok(match method {
        "analyze" => {
            let structure = if ignores {
                Structure::default()
            } else {
                structure::analyze(&text)
            };
            serde_json::to_value(structure)
                .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))?
        }
        "completion" if ignores => json!({ "items": [] }),
        "completion" => json!({ "items": service::complete(&text, offset) }),
        "definition" => service::definition(&text, offset)
            .into_iter()
            .map(place)
            .collect(),
        "references" => service::references(&text, offset)
            .into_iter()
            .map(place)
            .collect(),
        "hover" => service::hover(&text, offset).map_or(Value::Null, |(markdown, span)| {
            json!({ "markdown": markdown, "start": span.start, "end": span.end })
        }),
        _ => return Err(Error::new("plugin.extension.unsupported").with("method", method)),
    })
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
