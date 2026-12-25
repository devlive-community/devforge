//! Pyright, the language server: the user's own, the one on the `PATH`, or a downloaded one
//! that Node.js runs.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::interpreter::{self, Find};
use crate::tools::PYRIGHT;

/// The program npm installs.
const PROGRAM: &str = "pyright-langserver";

/// How the IDE starts the language server, or none when it is to be downloaded first; `own` is
/// the program the user chose, `data` the plugin's folder.
pub fn launch(own: &str, data: &Path, find: &Find<'_>) -> Result<Option<Value>> {
    let own = own.trim();
    let program = if own.is_empty() {
        find(PROGRAM)
    } else if Path::new(own).is_file() {
        Some(PathBuf::from(own))
    } else {
        return Err(Error::new("python.server-missing").with("path", own));
    };
    if let Some(program) = program {
        return Ok(Some(json!({ "command": program, "args": ["--stdio"] })));
    }
    // Without Node.js there is no use in downloading.
    let node = find("node").ok_or_else(|| Error::new("python.node-missing"))?;
    Ok(PYRIGHT
        .installed(data)
        .map(|entry| json!({ "command": node, "args": [entry, "--stdio"] })))
}

/// What Pyright is told of the project at `project`; `own` is the interpreter the user chose.
///
/// Pyright runs the interpreter it is given, to ask where packages are. One that came with the
/// project is not run by just opening a file: the packages of a virtual environment are found
/// here instead.
pub fn settings(project: &Path, own: &str, find: &Find<'_>) -> Value {
    let own = Some(own.trim()).filter(|own| !own.is_empty());
    let chosen = own.map(|own| project.join(own)).filter(|own| own.is_file());
    let packages = match chosen {
        Some(_) => None,
        None => interpreter::environment(project, project)
            .and_then(|environment| interpreter::packages(&environment)),
    };
    let mut python = json!({ "analysis": {
        "autoSearchPaths": true,
        "diagnosticMode": "openFilesOnly",
        "extraPaths": packages.into_iter().collect::<Vec<_>>(),
    } });
    if let Some(program) = chosen.or_else(|| interpreter::installed(find)) {
        python["pythonPath"] = json!(program);
    }
    json!({ "python": python })
}

#[cfg(test)]
#[path = "server_test.rs"]
mod tests;
