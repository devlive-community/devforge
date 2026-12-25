//! The Nginx plugin's code: what the editor shows of a configuration file (`analyze` of the
//! platform's structure point) and `completion`, `definition`, `references` and `hover` of its
//! language service.

pub mod names;
pub mod parse;
pub mod service;
pub mod structure;
pub mod words;

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde_json::{Value, json};

use crate::parse::Span;
use crate::structure::Structure;

/// The Nginx plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct NginxPlugin;

#[derive(Debug, serde::Deserialize)]
struct Args {
    #[serde(default)]
    path: PathBuf,
    text: String,
    #[serde(default)]
    offset: usize,
}

impl Plugin for NginxPlugin {
    fn call_extension(
        &self,
        _host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if implementation == "nginx" {
            answer(method, args)
        } else {
            Err(Error::new("plugin.extension.unsupported").with("implementation", implementation))
        }
    }
}

/// Whether the file at `path` is one of Nginx's: many programs call their files `.conf`.
pub fn is_nginx(path: &Path, text: &str) -> bool {
    let named = path.to_string_lossy().to_lowercase();
    if named.contains("nginx") || named.ends_with(".vhost") {
        return true;
    }
    // Blocks only Nginx has, or its commonest directives, at the start of a line. Some have
    // blocks of the same names, but no `;`.
    let mut lines = text.lines().map(str::trim);
    let ended = text.lines().any(|line| line.trim_end().ends_with(';'));
    lines.any(|line| {
        let word = line.split([' ', '\t', '{']).next().unwrap_or(line);
        match word {
            "server" | "http" | "events" | "stream" => ended && line.ends_with('{'),
            "location" | "upstream" => line.ends_with('{'),
            "proxy_pass" | "server_name" | "proxy_set_header" | "add_header" | "fastcgi_pass" => {
                line.ends_with(';')
            }
            _ => false,
        }
    })
}

/// Answers `method` of the structure provider or the language service.
pub fn answer(method: &str, args: Value) -> Result<Value> {
    let Args { path, text, offset } = serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
    let ours = is_nginx(&path, &text);
    let place = |span: Span| json!({ "path": path, "start": span.start, "end": span.end });
    Ok(match method {
        "analyze" => {
            let structure = if ours {
                structure::analyze(&text)
            } else {
                Structure::default()
            };
            serde_json::to_value(structure)
                .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))?
        }
        "completion" if !ours => json!({ "items": [] }),
        "completion" => json!({ "items": service::complete(&text, offset) }),
        "definition" | "references" if !ours => json!([]),
        "definition" => match service::included(&path, &text, offset) {
            Some(file) => json!([{ "path": file, "start": 0, "end": 0 }]),
            None => service::definition(&text, offset)
                .into_iter()
                .map(place)
                .collect(),
        },
        "references" => service::references(&text, offset)
            .into_iter()
            .map(place)
            .collect(),
        "hover" if !ours => Value::Null,
        "hover" => service::hover(&text, offset).map_or(Value::Null, |(markdown, span)| {
            json!({ "markdown": markdown, "start": span.start, "end": span.end })
        }),
        _ => return Err(Error::new("plugin.extension.unsupported").with("method", method)),
    })
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
