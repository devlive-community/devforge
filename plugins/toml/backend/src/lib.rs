//! The TOML plugin's code: what the editor shows of TOML files, checked against the file's
//! schema (see [`devforge_json_schema`]), and `completion`, `hover` and `definition` of the
//! language service.

pub mod parse;
pub mod place;
pub mod service;
pub mod shown;
pub mod structure;
pub mod tree;

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use devforge_base::{Error, Result};
use devforge_json_schema::{Loader, Remote, Settings, Span};
use devforge_process_sdk::{Cx, Host, Plugin};
use serde_json::{Value, json};

use crate::service::Asked;

/// The largest schema or catalog read from the network.
const MAX_SCHEMA_BYTES: u64 = 16 * 1024 * 1024;

/// The TOML plugin as the IDE runs it.
#[derive(Default)]
pub struct TomlPlugin {
    loader: OnceLock<Arc<Loader>>,
}

impl std::fmt::Debug for TomlPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TomlPlugin").finish_non_exhaustive()
    }
}

/// The network as the IDE lets the plugin use it.
struct HostRemote(Host);

impl Remote for HostRemote {
    fn fetch(&self, url: &str) -> std::result::Result<String, String> {
        let fetched = self
            .0
            .fetch(url, Some(MAX_SCHEMA_BYTES))
            .map_err(|e| e.to_string())?;
        if (200..300).contains(&fetched.status) {
            Ok(fetched.text)
        } else {
            Err(format!("status {}", fetched.status))
        }
    }

    fn changed(&self) {
        let _ = self.0.structure_changed();
    }
}

#[derive(Debug, serde::Deserialize)]
struct Args {
    #[serde(default)]
    path: PathBuf,
    text: String,
    #[serde(default)]
    offset: usize,
}

fn shown(structure: &shown::Structure) -> Result<Value> {
    serde_json::to_value(structure)
        .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
}

fn places(found: Vec<(PathBuf, Span)>) -> Value {
    let place = |(path, span): (PathBuf, Span)| json!({ "path": path, "start": span.start, "end": span.end });
    found.into_iter().map(place).collect()
}

fn unsupported(method: &str) -> Error {
    Error::new("plugin.extension.unsupported").with("method", method)
}

/// Answers `method` about a TOML file.
pub fn answer_toml(asked: &Asked<'_>, method: &str) -> Result<Value> {
    Ok(match method {
        "analyze" => {
            let path = asked.path.to_string_lossy();
            let structure = structure::analyze(asked.loader, asked.settings, &path, asked.text);
            shown(&structure)?
        }
        "completion" => json!({ "items": service::complete(asked) }),
        "definition" => places(service::definition(asked)),
        "hover" => match service::hover(asked) {
            Some((markdown, span)) => {
                json!({ "markdown": markdown, "start": span.start, "end": span.end })
            }
            None => Value::Null,
        },
        _ => return Err(unsupported(method)),
    })
}

impl Plugin for TomlPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        let Args { path, text, offset } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        match implementation {
            "toml" => {
                let loader = self.loader.get_or_init(|| {
                    let cache = std::env::var_os("DEVFORGE_PLUGIN_DATA")
                        .map(|data| PathBuf::from(data).join("schemas"));
                    Arc::new(Loader::new(Arc::new(HostRemote(cx.host().clone())), cache))
                });
                let settings = cx
                    .settings(&["toml.schemas", "toml.schemaDownload"])
                    .map(|values| Settings::from_values(&values, "toml"))
                    .unwrap_or_default();
                let asked = Asked {
                    loader,
                    settings: &settings,
                    path: &path,
                    text: &text,
                    offset,
                };
                answer_toml(&asked, method)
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
