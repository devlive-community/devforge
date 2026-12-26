//! The Protocol Buffers plugin's code: what the editor shows of a `.proto` file (`analyze` of
//! the platform's structure point) and `completion`, `definition`, `references`, `hover` and
//! `rename` of its language service, which look at every file of the project.

pub mod parse;
pub mod project;
pub mod service;
pub mod structure;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde_json::{Value, json};

use crate::project::{Projects, Texts, World, is_proto};

const DOCUMENT_SAVED: &str = "platform.document.saved";

/// The Protocol Buffers plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct ProtobufPlugin {
    projects: Projects,
    /// The project each folder asked about is in.
    roots: Mutex<HashMap<PathBuf, PathBuf>>,
}

#[derive(Debug, serde::Deserialize)]
struct Args {
    #[serde(default)]
    path: PathBuf,
    text: String,
    #[serde(default)]
    offset: usize,
    #[serde(default, rename = "newName")]
    new_name: String,
}

/// Answers `method` about the first file of `world`.
pub fn answer(world: &World, method: &str, offset: usize, new_name: &str) -> Result<Value> {
    let place = |path: &Path, span: parse::Span| json!({ "path": path, "start": span.start, "end": span.end });
    Ok(match method {
        "analyze" => {
            let current = world.current();
            let structure = structure::analyze(&current.text, &current.file, Some(world));
            serde_json::to_value(structure)
                .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))?
        }
        "completion" => json!({ "items": service::complete(world, offset) }),
        "definition" => service::definition(world, offset)
            .map(|(proto, span)| place(&proto.path, span))
            .into_iter()
            .collect(),
        "references" => {
            let found = service::symbol(world, offset).map(|symbol| symbol.found);
            let files = found.map(|found| service::references(world, &found));
            let places = files.into_iter().flatten().flat_map(|(proto, spans)| {
                let one = |span| place(&proto.path, span);
                spans.into_iter().map(one).collect::<Vec<_>>()
            });
            places.collect()
        }
        "hover" => match service::hover(world, offset) {
            Some((markdown, span)) => {
                json!({ "markdown": markdown, "start": span.start, "end": span.end })
            }
            None => Value::Null,
        },
        "prepareRename" => service::prepare_rename(world, offset),
        "rename" => service::rename(world, offset, new_name.trim()),
        _ => return Err(Error::new("plugin.extension.unsupported").with("method", method)),
    })
}

impl ProtobufPlugin {
    /// The open project `path` is in, the nearest.
    fn root(&self, cx: &Cx, path: &Path) -> Option<PathBuf> {
        let mut roots = self.roots.lock().unwrap_or_else(|p| p.into_inner());
        let folder = path.parent()?;
        if let Some(root) = roots.get(folder) {
            return Some(root.clone());
        }
        let opened = |folder: &&Path| {
            cx.request("workspace/get", json!({ "project": folder }))
                .is_ok_and(|project| !project.is_null())
        };
        let root = folder.ancestors().find(opened)?.to_path_buf();
        roots.insert(folder.to_path_buf(), root.clone());
        Some(root)
    }
}

/// What editors have of the files that may differ from the disk.
fn open_texts(cx: &Cx, but: &Path) -> Texts {
    let mut texts = Texts::new();
    for path in cx.host().open_documents().unwrap_or_default() {
        if is_proto(&path)
            && path != but
            && let Ok(Some(text)) = cx.host().editor_text(&path)
        {
            texts.insert(path, text);
        }
    }
    texts
}

impl Plugin for ProtobufPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if implementation != "protobuf" {
            return Err(
                Error::new("plugin.extension.unsupported").with("implementation", implementation)
            );
        }
        let Args {
            path,
            text,
            offset,
            new_name,
        } = serde_json::from_value(args)
            .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))?;
        let root = self.root(cx, &path);
        let unsaved = open_texts(cx, &path);
        let world = self.projects.world(root.as_deref(), &path, &text, &unsaved);
        answer(&world, method, offset, &new_name)
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        // What one file declares decides what is a mistake in another.
        if topic == DOCUMENT_SAVED
            && event["path"]
                .as_str()
                .is_some_and(|p| is_proto(Path::new(p)))
        {
            let _ = cx.host().structure_changed();
        }
    }
}
