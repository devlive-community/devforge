//! The YAML plugin's code. It contributes the extension `yaml` (implementation
//! `yaml`) to the platform's point `org.devlive.devforge.platform.languageStructure`,
//! whose `analyze` (`{path, version, text}`) answers what the editor shows of the file from
//! its syntax tree (see [`devforge_yaml_ide::analyze`]), checked against the file's schema (see
//! [`devforge_json_schema`]), and to `languageService`: completion and hover from the schema, and
//! the anchor of an alias.

pub mod service;

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use devforge_base::{Error, Result};
use devforge_json_schema::{Loader, Remote, Settings};
use devforge_process_sdk::{Cx, Host, Indentation, Plugin};
use serde_json::{Map, Value, json};

use crate::service::Asked;

/// The setting of how far a level is indented.
const INDENT_SIZE: &str = "yaml.indentSize";

/// The largest schema or catalog read from the network.
const MAX_SCHEMA_BYTES: u64 = 16 * 1024 * 1024;

/// The YAML plugin as the IDE runs it.
#[derive(Default)]
pub struct YamlPlugin {
    loader: OnceLock<Arc<Loader>>,
}

impl std::fmt::Debug for YamlPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("YamlPlugin").finish_non_exhaustive()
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
    path: String,
    text: String,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    injectors: Vec<devforge_yaml_ide::Injector>,
}

fn arguments(args: Value) -> Result<Args> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

impl Plugin for YamlPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("yaml", "format") => {
                let setting = indent(&cx.settings(&[INDENT_SIZE])?);
                // Less than two would put a list's items where its key is.
                let indent = Indentation::of(&args).size_or(setting).max(2);
                format(args, indent)
            }
            ("yaml", _) => {
                let loader = self.loader.get_or_init(|| {
                    let cache = std::env::var_os("DEVFORGE_PLUGIN_DATA")
                        .map(|data| PathBuf::from(data).join("schemas"));
                    Arc::new(Loader::new(Arc::new(HostRemote(cx.host().clone())), cache))
                });
                let values = cx.settings(&["yaml.schemas", "yaml.schemaDownload", INDENT_SIZE]);
                let values = values.unwrap_or_default();
                let settings = Settings::from_values(&values, "yaml");
                answer(loader, &settings, indent(&values), method, args)
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

/// Answers `method` about a YAML file: `analyze` of the structure point (`{path, text,
/// injectors?}`) with the structure of the file, the pieces of other languages the injectors
/// ask for and what its schema finds; `completion`, `hover` and `definition` of the language
/// service.
pub fn answer(
    loader: &Arc<Loader>,
    settings: &Settings,
    indent: usize,
    method: &str,
    args: Value,
) -> Result<Value> {
    let Args {
        path,
        text,
        offset,
        injectors,
    } = arguments(args)?;
    let asked = Asked {
        loader,
        settings,
        path: &path,
        text: &text,
        offset,
        indent,
    };
    Ok(match method {
        "analyze" => {
            let mut structure = devforge_yaml_ide::analyze_with(&text, &injectors);
            structure.diagnostics.extend(service::problems(&asked));
            structure.diagnostics.sort_by_key(|d| (d.start, d.end));
            serde_json::to_value(structure)
                .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))?
        }
        "completion" => json!({ "items": service::complete(&asked) }),
        "hover" => match service::hover(&asked) {
            Some((markdown, span)) => {
                json!({ "markdown": markdown, "start": span.start, "end": span.end })
            }
            None => Value::Null,
        },
        "definition" => devforge_yaml_ide::place::anchor(&text, offset)
            .map(|at| json!({ "path": path, "start": at.start, "end": at.end }))
            .into_iter()
            .collect(),
        _ => return Err(Error::new("plugin.extension.unsupported").with("method", method)),
    })
}

/// `format` of the platform's formatter point: `{text}` (the rest of `{path, version, text}`
/// is not needed) to `{text}`, or to `{reason}` when the file is left as it is.
pub fn format(args: Value, indent: usize) -> Result<Value> {
    let Args { text, .. } = arguments(args)?;
    Ok(match devforge_yaml_ide::format::format(&text, indent) {
        Ok(text) => json!({ "text": text }),
        Err(declined) => json!({ "reason": declined.key() }),
    })
}

/// The spaces of a level, from the plugin's settings.
fn indent(values: &Map<String, Value>) -> usize {
    values
        .get(INDENT_SIZE)
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value.clamp(2, 16)).ok())
        .unwrap_or(2)
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
