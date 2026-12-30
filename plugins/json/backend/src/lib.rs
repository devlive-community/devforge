//! The JSON plugin's code. It contributes the extension `json` (implementation `json`) to the
//! platform's point `org.devlive.devforge.platform.languageStructure`, whose `analyze`
//! (`{path, version, text}`) answers what the editor shows of the file from its syntax tree
//! (see [`devforge_json_ide`]), checked against the file's schema (see [`devforge_json_schema`]),
//! and to `languageService`: completion and hover from the schema, and where a `$ref` leads.

pub mod service;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use devforge_base::{Error, Result};
use devforge_json_ide::{Diagnostic, Document, Leniency, SchemaRef, Structure};
use devforge_json_schema::{Loader, Remote, Settings, Status, glob};
use devforge_process_sdk::{Cx, Host, Indentation, Plugin};
use serde_json::{Map, Value, json};

/// The setting of how far a level is indented.
const INDENT_SIZE: &str = "json.indentSize";
/// The largest schema or catalog read from the network.
const MAX_SCHEMA_BYTES: u64 = 16 * 1024 * 1024;
/// How many rounds of loading the local schemas a schema refers to one analysis may take.
const MAX_ROUNDS: usize = 4;

/// File names whose files are read by tools that accept comments and trailing commas.
const LENIENT_NAMES: [&str; 5] = [
    "tsconfig*.json",
    "jsconfig*.json",
    "devcontainer.json",
    ".devcontainer.json",
    ".eslintrc.json",
];

/// The JSON plugin as the IDE runs it.
#[derive(Default)]
pub struct JsonPlugin {
    loader: OnceLock<Arc<Loader>>,
}

impl std::fmt::Debug for JsonPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JsonPlugin").finish_non_exhaustive()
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
struct AnalyzeArgs {
    #[serde(default)]
    path: String,
    text: String,
    #[serde(default)]
    offset: usize,
    /// A piece of JSON in a file of another language.
    #[serde(default)]
    injected: bool,
}

impl Plugin for JsonPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("json", "format") => {
                let own = Indentation::of(&args);
                let indent = own.size_or(indent(&cx.settings(&[INDENT_SIZE])?));
                let mut answer = format(args, indent)?;
                if own.tabs == Some(true)
                    && let Some(text) = answer["text"].as_str()
                {
                    answer["text"] = with_tabs(text, indent).into();
                }
                Ok(answer)
            }
            ("json", _) => {
                let loader = self.loader.get_or_init(|| {
                    let cache = std::env::var_os("DEVFORGE_PLUGIN_DATA")
                        .map(|data| PathBuf::from(data).join("schemas"));
                    Arc::new(Loader::new(Arc::new(HostRemote(cx.host().clone())), cache))
                });
                let settings = cx
                    .settings(&["json.schemas", "json.schemaDownload"])
                    .map(|values| Settings::from_values(&values, "json"))
                    .unwrap_or_default();
                match method {
                    "analyze" => analyze(loader, &settings, args),
                    _ => serve(loader, &settings, method, args),
                }
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}

/// `completion`, `hover` and `definition` of the language service, asked with `{path, text,
/// offset}`.
pub fn serve(
    loader: &Arc<Loader>,
    settings: &Settings,
    method: &str,
    args: Value,
) -> Result<Value> {
    let AnalyzeArgs {
        path, text, offset, ..
    } = serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))?;
    let asked = service::Asked {
        loader,
        settings,
        path: &path,
        text: &text,
        offset,
    };
    Ok(match method {
        "completion" => json!({ "items": service::complete(&asked) }),
        "hover" => match service::hover(&asked) {
            Some((markdown, span)) => {
                json!({ "markdown": markdown, "start": span.start, "end": span.end })
            }
            None => Value::Null,
        },
        "definition" => devforge_json_ide::place::reference(&text, offset)
            .map(|at| json!({ "path": path, "start": at.start, "end": at.end }))
            .into_iter()
            .collect(),
        _ => return Err(Error::new("plugin.extension.unsupported").with("method", method)),
    })
}

/// `analyze` of the structure point: `{path, text, injected?}` (the version is not needed) to
/// the structure of that file. Injected JSON is checked only against a schema it names
/// itself: the path of its host file says nothing of it.
pub fn analyze(loader: &Arc<Loader>, settings: &Settings, args: Value) -> Result<Value> {
    let AnalyzeArgs {
        path,
        text,
        injected,
        ..
    } = serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))?;
    serde_json::to_value(structure(loader, settings, &path, &text, injected))
        .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
}

/// The structure of the file at `path` holding `text`, or of a piece of JSON in it.
pub fn structure(
    loader: &Arc<Loader>,
    settings: &Settings,
    path: &str,
    text: &str,
    injected: bool,
) -> Structure {
    let document = Document::parse(text);
    let declared = document.declared_schema();
    let url = if injected && declared.is_none() {
        None
    } else {
        loader.choose(
            path,
            declared.as_ref().map(|(url, _)| url.as_str()),
            settings,
        )
    };
    let status = url
        .as_ref()
        .map(|url| loader.ensure(url, settings.download));
    let mut rounds = 0;
    loop {
        let (mut structure, missing) = {
            let state = loader.state();
            let schema = url
                .as_deref()
                .filter(|_| status == Some(Status::Ready))
                .map(|url| SchemaRef {
                    set: &state.set,
                    url,
                });
            let leniency = leniency(
                path,
                schema
                    .and_then(|s| s.set.lookup(s.url))
                    .map(|(root, _)| root),
            );
            document.analyze(leniency, schema)
        };
        rounds += 1;
        // Schemas the schema refers to: those read at once take another round.
        let loaded = missing
            .iter()
            .filter(|reference| loader.ensure(reference, settings.download) == Status::Ready)
            .count();
        if loaded > 0 && rounds < MAX_ROUNDS {
            continue;
        }
        if let (Some((_, at)), Some(Status::Unavailable), Some(url)) = (&declared, status, &url) {
            let mut params = Map::new();
            params.insert("url".into(), Value::String(url.clone()));
            structure.diagnostics.push(Diagnostic {
                start: at.start,
                end: at.end,
                severity: "warning",
                key: "json.schema.unavailable",
                params: params.into_iter().collect(),
            });
            structure.diagnostics.sort_by_key(|d| (d.start, d.end));
        }
        return structure;
    }
}

/// What the file may hold beyond JSON: what its kind of file is read with, or what its
/// schema says (`allowComments`, `allowTrailingCommas`).
fn leniency(path: &str, schema: Option<&Value>) -> Leniency {
    let by_name = Path::new(path).extension().is_some_and(|e| e == "jsonc")
        || glob::matches_any(&LENIENT_NAMES.map(str::to_string), path);
    let flag = |key: &str| schema.and_then(|s| s.get(key)).and_then(Value::as_bool) == Some(true);
    Leniency {
        comments: by_name || flag("allowComments"),
        trailing_commas: by_name || flag("allowTrailingCommas"),
    }
}

/// `format` of the platform's formatter point: `{text}` (the rest of `{path, version, text}`
/// is not needed) to `{text}`, or to `{reason}` when the file is left as it is.
pub fn format(args: Value, indent: usize) -> Result<Value> {
    let AnalyzeArgs { text, .. } = serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))?;
    Ok(match devforge_json_ide::format::format(&text, indent) {
        Ok(text) => json!({ "text": text }),
        Err(declined) => json!({ "reason": declined.key() }),
    })
}

/// `text`, indented with `indent` spaces a level, with a tab a level.
fn with_tabs(text: &str, indent: usize) -> String {
    text.split_inclusive('\n')
        .map(|line| {
            let spaces = line.len() - line.trim_start_matches(' ').len();
            let levels = spaces / indent.max(1);
            "\t".repeat(levels) + &line[levels * indent..]
        })
        .collect()
}

/// The spaces of a level, from the plugin's settings.
fn indent(values: &Map<String, Value>) -> usize {
    values
        .get(INDENT_SIZE)
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value.clamp(1, 16)).ok())
        .unwrap_or(2)
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
