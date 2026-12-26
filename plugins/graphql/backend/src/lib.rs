//! The GraphQL plugin's code: what the editor shows of schemas and operations (`analyze` of the
//! platform's structure point) and `completion`, `definition`, `references`, `hover` and
//! `rename` of its language service. The schema is what all files of the project declare, or
//! the saved answer to an introspection query.

pub mod parse;
pub mod schema;
pub mod service;
pub mod structure;
pub mod walk;

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::project_files::ProjectFiles;
use devforge_process_sdk::{Cx, Plugin};
use serde_json::{Value, json};

use crate::parse::Span;
use crate::schema::{Source, is_ours};
use crate::service::World;

const DOCUMENT_SAVED: &str = "platform.document.saved";

/// The GraphQL plugin as the IDE runs it.
#[derive(Debug)]
pub struct GraphqlPlugin {
    files: ProjectFiles<Source>,
}

impl Default for GraphqlPlugin {
    fn default() -> Self {
        Self {
            files: ProjectFiles::new(is_ours, Source::new),
        }
    }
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
    let place = |source: &Source, span: Span| {
        // A saved answer of a server has no place of its own for it.
        let span = if source.written {
            span
        } else {
            Span::default()
        };
        json!({ "path": source.path, "start": span.start, "end": span.end })
    };
    Ok(match method {
        "analyze" => {
            let current = world.current();
            let found = world.walk(current);
            let structure = structure::analyze(&current.text, &current.file, found);
            serde_json::to_value(structure)
                .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))?
        }
        "completion" => json!({ "items": service::complete(world, offset) }),
        "definition" => service::definition(world, offset)
            .map(|at| place(&at.source, at.span))
            .into_iter()
            .collect(),
        "references" => {
            let files = service::references_at(world, offset).into_iter();
            let places = files.flat_map(|(source, spans)| {
                let one = |span| place(&source, span);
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

impl Plugin for GraphqlPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if implementation != "graphql" {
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
        let root = self.files.root(cx, &path);
        let unsaved = self.files.unsaved(cx, &path);
        let world = World::new(self.files.all(root.as_deref(), &path, &text, &unsaved));
        answer(&world, method, offset, &new_name)
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        // What a schema declares decides what is a mistake in an operation.
        let ours = |path: &str| self.files.is_one(Path::new(path));
        if topic == DOCUMENT_SAVED && event["path"].as_str().is_some_and(ours) {
            let _ = cx.host().structure_changed();
        }
    }
}
