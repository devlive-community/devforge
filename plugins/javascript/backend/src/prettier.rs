//! Formatting files with the Prettier a project has installed, by its configuration. It runs code
//! of the project, so only where the user allowed it (see [`crate::consent`]).

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::worker::{Program, Stop, Workers};

const SCRIPT: &str = include_str!("prettier.js");

/// The Prettier for `file` of `project`: the folder it is installed for. Only one the project
/// says it uses: others bring it along.
pub fn installed(project: &Path, file: &Path) -> Option<PathBuf> {
    if file.components().any(|c| c.as_os_str() == "node_modules") {
        return None;
    }
    let above = || {
        file.ancestors()
            .skip(1)
            .take_while(|dir| dir.starts_with(project))
    };
    let folder = above().find(|dir| dir.join("node_modules/prettier/package.json").is_file())?;
    above().any(uses).then(|| folder.to_path_buf())
}

/// Whether the project of `folder` uses Prettier: it has a configuration or names it.
fn uses(folder: &Path) -> bool {
    let package = std::fs::read_to_string(folder.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or_default();
    let named = ["dependencies", "devDependencies"]
        .iter()
        .any(|kind| package[kind]["prettier"].is_string());
    named
        || package.get("prettier").is_some()
        || std::fs::read_dir(folder).is_ok_and(|entries| {
            entries.filter_map(|entry| entry.ok()).any(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                name == ".prettierrc"
                    || name.starts_with(".prettierrc.")
                    || name.starts_with("prettier.config.")
            })
        })
}

/// The running Prettiers.
#[derive(Debug, Default)]
pub struct Formatters(Workers);

impl Formatters {
    /// `text` of `file` as the Prettier installed for `folder` writes it, as a formatter
    /// answers.
    pub fn format(&self, node: &Path, folder: &Path, file: &Path, text: &str) -> Result<Value> {
        let program = Program {
            script: SCRIPT,
            args: vec![folder.join("node_modules/prettier").display().to_string()],
            folder: folder.to_path_buf(),
            config: Some(folder.join("node_modules/prettier/package.json")),
        };
        let question = json!({ "path": file, "text": text });
        let answer = self
            .0
            .ask(node, &program, &question)
            .map_err(|stop| match stop {
                Stop::Slow => Error::new("javascript.prettier-slow"),
                Stop::Failed(reason) => {
                    Error::new("javascript.prettier-failed").with("reason", reason)
                }
            })?;
        Ok(if answer["text"].is_string() {
            json!({ "text": answer["text"] })
        } else if answer["syntax"] == json!(true) {
            json!({ "reason": "prettier.syntax" })
        } else {
            json!({ "pass": true })
        })
    }

    /// Ends every Prettier.
    pub fn stop(&self) {
        self.0.stop();
    }
}

#[cfg(test)]
#[path = "prettier_test.rs"]
mod tests;
