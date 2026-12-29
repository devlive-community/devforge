//! The CI plugin's code: what a GitHub Actions workflow or a GitLab CI file names, over the files
//! it is read with. Its keys and their values are the YAML plugin's matter, by their schema.

pub mod expression;
pub mod github;
pub mod gitlab;
pub mod model;
pub mod service;

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde_json::{Value, json};

use crate::model::Read;

const DOCUMENT_SAVED: &str = "platform.document.saved";
/// A larger file is no pipeline.
const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// The CI plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct CiPlugin;

#[derive(Debug, serde::Deserialize)]
struct Args {
    path: PathBuf,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    offset: usize,
    #[serde(default, rename = "newName")]
    new_name: String,
}

/// The file at `path` as it is on disk.
pub fn on_disk(path: &Path) -> Option<String> {
    let data = std::fs::metadata(path).ok()?;
    if !data.is_file() || data.len() > MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Answers `method` about the file at `path`.
pub fn answer(
    path: &Path,
    text: &str,
    method: &str,
    offset: usize,
    new_name: &str,
    read: Read,
) -> Result<Value> {
    let Some(world) = service::world(path, text, read) else {
        return Ok(match method {
            "completion" => json!({ "items": [] }),
            "definition" | "references" => json!([]),
            _ => Value::Null,
        });
    };
    Ok(match method {
        "check" => service::check(&world, read),
        "completion" => json!({ "items": service::complete(&world, read, offset) }),
        "definition" => service::definition(&world, read, offset),
        "references" => service::references(&world, read, offset),
        "hover" => service::hover(&world, read, offset),
        "prepareRename" => service::prepare_rename(&world, read, offset),
        "rename" => service::rename(&world, read, offset, new_name.trim()),
        _ => return Err(Error::new("plugin.extension.unsupported").with("method", method)),
    })
}

impl Plugin for CiPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if implementation != "ci" {
            return Err(
                Error::new("plugin.extension.unsupported").with("implementation", implementation)
            );
        }
        let args: Args = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        // Asked for only once a file of the pipeline is read: most YAML files are none.
        let open = std::cell::OnceCell::new();
        let read = |path: &Path| {
            let open: &Vec<PathBuf> =
                open.get_or_init(|| cx.host().open_documents().unwrap_or_default());
            let edited = open.iter().any(|p| p == path);
            let edited = edited.then(|| cx.host().editor_text(path).ok().flatten());
            edited.flatten().or_else(|| on_disk(path))
        };
        // A checker is given the path alone, once the file is saved.
        let Some(text) = args.text.or_else(|| on_disk(&args.path)) else {
            return Ok(Value::Null);
        };
        answer(
            &args.path,
            &text,
            method,
            args.offset,
            &args.new_name,
            &read,
        )
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        // What one file declares decides what is a mistake in another.
        let path = event["path"].as_str().map(Path::new);
        if topic == DOCUMENT_SAVED && path.is_some_and(github::is_yaml) {
            let _ = cx.host().check_files();
        }
    }
}
