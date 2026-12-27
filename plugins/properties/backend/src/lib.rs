//! The Properties plugin's code. It contributes the extension `properties` (implementation
//! `properties`) to the platform's point `org.devlive.devforge.platform.languageStructure`,
//! whose `analyze` (`{path, version, text}`) answers what the editor shows of the file from
//! its syntax tree (see [`devforge_properties_ide::analyze`]). Files that differ only in their
//! language are translations: see [`bundles`] for the window that shows them and for code that
//! names their keys.

pub mod bundles;
pub mod texts;
pub mod usages;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, PROJECT_OPENED, Plugin, PluginMutex, UiCaller};
use serde_json::Value;

use crate::bundles::Files;

/// The Properties plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct PropertiesPlugin {
    /// The project each window shows.
    windows: PluginMutex<HashMap<String, PathBuf>>,
}

/// The events of a closed window and of a saved file.
const WINDOW_CLOSED: &str = "platform.window.closed";
const DOCUMENT_SAVED: &str = "platform.document.saved";

/// Files as the editor holds them, the open ones, or as they are on the disk.
struct Edited<'a> {
    host: &'a Host,
    open: Vec<PathBuf>,
}

impl<'a> Edited<'a> {
    fn new(host: &'a Host) -> Self {
        let open = host.open_documents().unwrap_or_default();
        Self { host, open }
    }
}

impl Files for Edited<'_> {
    fn text(&self, path: &Path) -> Option<String> {
        if self.open.iter().any(|open| open == path)
            && let Ok(Some(text)) = self.host.editor_text(path)
        {
            return Some(text);
        }
        let bytes = std::fs::read(path).ok()?;
        // Old files are Latin-1, whose bytes are the first characters of Unicode.
        Some(String::from_utf8(bytes).unwrap_or_else(|error| {
            error
                .as_bytes()
                .iter()
                .map(|byte| char::from(*byte))
                .collect()
        }))
    }
}

#[derive(Debug, serde::Deserialize)]
struct CodeArgs {
    path: PathBuf,
    text: String,
    offset: usize,
}

#[derive(Debug, serde::Deserialize)]
struct CheckArgs {
    project: PathBuf,
    path: PathBuf,
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

#[derive(Debug, serde::Deserialize)]
struct AnalyzeArgs {
    text: String,
}

impl Plugin for PropertiesPlugin {
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("properties", "analyze") => analyze(args),
            ("translations", "completion" | "definition" | "hover") => {
                let CodeArgs { path, text, offset } = parse(args)?;
                let project = self
                    .windows
                    .lock()
                    .values()
                    .filter(|project| path.starts_with(project))
                    .max_by_key(|project| project.as_os_str().len())
                    .cloned();
                let files = Edited::new(cx.host());
                Ok(bundles::in_code(
                    project.as_deref(),
                    method,
                    &path,
                    &text,
                    offset,
                    &files,
                ))
            }
            ("translations", "check") => {
                let CheckArgs { project, path } = parse(args)?;
                let files = Edited::new(cx.host());
                // Gone since: nothing to say of it.
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                Ok(bundles::check(&project, &path, &text, &files))
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn ui_request(&self, cx: &Cx, caller: &UiCaller, method: &str, params: Value) -> Result<Value> {
        let project = caller
            .project
            .as_deref()
            .ok_or_else(|| Error::new("translations.no-project"))?;
        let files = Edited::new(cx.host());
        match method {
            "translations" => Ok(bundles::view(project, &files)),
            "usages" => {
                let key = params["key"].as_str().unwrap_or_default();
                Ok(usages::view(project, key, &files))
            }
            "change" => bundles::change(project, parse(params)?, &files),
            _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        let text = |key: &str| event[key].as_str().unwrap_or_default();
        match topic {
            PROJECT_OPENED => {
                let project = PathBuf::from(text("project"));
                self.windows.lock().insert(text("window").into(), project);
            }
            WINDOW_CLOSED => {
                self.windows.lock().remove(text("window"));
            }
            DOCUMENT_SAVED if texts::Format::of(Path::new(text("path"))).is_some() => {
                let told = cx.host().emit(None, "changed", Value::Null);
                // Code may name a key that is there now, or is gone.
                if let Err(error) = told.and_then(|()| cx.host().check_files()) {
                    eprintln!("devforge-properties: the window was not told: {error}");
                }
            }
            _ => {}
        }
    }
}

/// `analyze` of the structure point: `{text}` (the rest of `{path, version, text}` is not
/// needed) to the structure of that file.
pub fn analyze(args: Value) -> Result<Value> {
    let AnalyzeArgs { text } = parse(args)?;
    serde_json::to_value(devforge_properties_ide::analyze(&text))
        .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
