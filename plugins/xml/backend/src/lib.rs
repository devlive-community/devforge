//! The XML plugin's code. It contributes the extension `xml` (implementation `xml`) to the
//! platform's point `org.devlive.devforge.platform.languageStructure`, whose `analyze`
//! (`{path, version, text, injectors?}`) answers what the editor shows of the file from its syntax tree:
//! token colors, folds, the outline, tag pairs, selection ranges and well-formedness problems
//! (see [`devforge_xml_ide::analyze`]). Its language service `xml` answers `completion`,
//! `definition` and `hover` by the XML schemas (XSD) among the project's files, which the
//! problems of a document come from too. Nothing is fetched from elsewhere.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_base::{Error, Result};
use devforge_process_sdk::project_files::ProjectFiles;
use devforge_process_sdk::{Cx, Indentation, Plugin};
use devforge_xml_ide::schema::File;
use devforge_xml_ide::service;
use serde_json::{Map, Value, json};

/// The setting of how far a level is indented.
const INDENT_SIZE: &str = "xml.indentSize";

const DOCUMENT_SAVED: &str = "platform.document.saved";

/// The XML plugin as the IDE runs it.
#[derive(Debug)]
pub struct XmlPlugin {
    schemas: ProjectFiles<File>,
}

impl Default for XmlPlugin {
    fn default() -> Self {
        Self {
            schemas: ProjectFiles::new(is_schema, File::new),
        }
    }
}

fn is_schema(name: &str) -> bool {
    let end = name.len().checked_sub(4).and_then(|at| name.get(at..));
    end.is_some_and(|end| end.eq_ignore_ascii_case(".xsd"))
}

#[derive(Debug, serde::Deserialize)]
struct AnalyzeArgs {
    #[serde(default)]
    path: PathBuf,
    text: String,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    injectors: Vec<devforge_xml_ide::Injector>,
}

impl Plugin for XmlPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("xml", "analyze") => {
                let args = read(args)?;
                analyze(&args, || self.files(cx, &args))
            }
            ("xml", "completion" | "definition" | "hover") => {
                let args = read(args)?;
                Ok(answer(method, &args, &self.files(cx, &args)))
            }
            ("xml", "format") => {
                let setting = indent(&cx.settings(&[INDENT_SIZE])?);
                let indent = Indentation::of(&args).size_or(setting);
                format(args, indent)
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        // What a schema declares decides what is a mistake in a document.
        let ours = |path: &str| self.schemas.is_one(Path::new(path));
        if topic == DOCUMENT_SAVED && event["path"].as_str().is_some_and(ours) {
            let _ = cx.host().structure_changed();
        }
    }
}

impl XmlPlugin {
    /// The schemas of the project the file asked about is in, as editors have them.
    fn files(&self, cx: &Cx, args: &AnalyzeArgs) -> Vec<Arc<File>> {
        let path = &args.path;
        let Some(root) = self.schemas.root(cx, path) else {
            return Vec::new();
        };
        // One asked about itself is of its own text.
        let own = self.schemas.is_one(path);
        let own = own.then(|| Arc::new(File::new(path, &args.text)));
        if own.is_none() && self.schemas.list(&root).is_empty() {
            return Vec::new();
        }
        let unsaved = self.schemas.unsaved(cx, path);
        let others = self.schemas.all(Some(&root), path, "", &unsaved);
        own.into_iter().chain(others.into_iter().skip(1)).collect()
    }
}

fn read(args: Value) -> Result<AnalyzeArgs> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

/// `analyze` of the structure point: `{path, text, injectors?}` to the structure of that
/// document, with the pieces of other languages the injectors ask for and, when it is well
/// formed, the problems it has by the `schemas`.
fn analyze(args: &AnalyzeArgs, schemas: impl FnOnce() -> Vec<Arc<File>>) -> Result<Value> {
    let mut structure = devforge_xml_ide::analyze_with(&args.text, &args.injectors);
    if structure.diagnostics.is_empty() {
        let files = schemas();
        if !files.is_empty() {
            structure.diagnostics = service::problems(&files, &args.path, &args.text);
            structure.diagnostics.sort_by_key(|d| (d.start, d.end));
        }
    }
    serde_json::to_value(structure)
        .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
}

/// The language service's answers by the schemas `files`.
fn answer(method: &str, args: &AnalyzeArgs, files: &[Arc<File>]) -> Value {
    let AnalyzeArgs {
        path, text, offset, ..
    } = args;
    match method {
        "completion" => json!({ "items": service::complete(files, path, text, *offset) }),
        "definition" => service::definition(files, path, text, *offset)
            .map(|(path, span)| json!({ "path": path, "start": span.start, "end": span.end }))
            .into_iter()
            .collect(),
        _ => match service::hover(files, path, text, *offset) {
            Some((markdown, span)) => {
                json!({ "markdown": markdown, "start": span.start, "end": span.end })
            }
            None => Value::Null,
        },
    }
}

/// `format` of the platform's formatter point: `{text}` (the rest of `{path, version, text}`
/// is not needed) to `{text}`, or to `{reason}` when the file is left as it is.
pub fn format(args: Value, indent: usize) -> Result<Value> {
    let AnalyzeArgs { text, .. } = read(args)?;
    Ok(match devforge_xml_ide::format::format(&text, indent) {
        Ok(text) => json!({ "text": text }),
        Err(declined) => json!({ "reason": declined.key() }),
    })
}

/// The spaces of a level, from the plugin's settings.
fn indent(values: &Map<String, Value>) -> usize {
    values
        .get(INDENT_SIZE)
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value.clamp(1, 16)).ok())
        .unwrap_or(4)
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
