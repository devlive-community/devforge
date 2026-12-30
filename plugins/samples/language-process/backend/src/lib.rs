//! A language with an SDK and programs that run with it.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_fetched::Managed;
use devforge_native::chosen::chosen;
use devforge_native::sdk::{self, REGISTRY, REGISTRY_TIMEOUT, Sdk};
use devforge_native::wanted;
use devforge_process_sdk::{Cx, Plugin};
use serde_json::{Value, json};

/// The `kind` of plugin.toml.
const KIND: &str = "toy";

/// What the package managers call it. For archives its makers publish: `devforge_fetched::Releases`.
const PACKAGES: Managed = Managed {
    brew: &["toy"],
    brew_with: &[],
    winget: &[("Example.Toy", "1.0")],
    apt: &["toy"],
    dnf: &["toy"],
    pacman: &["toy"],
};

#[derive(Debug)]
pub struct Toy;

/// What the program at `path` says it is.
fn describe(path: &Path) -> Option<Sdk> {
    Some(Sdk {
        vendor: None,
        version: sdk::version(&sdk::ask(path, &["--version"])?)?,
        arch: String::new(),
        home: path.parent()?.to_path_buf(),
        programs: vec![("toy", path.to_path_buf())],
    })
}

/// The `toy` programs on this computer.
fn installed() -> Vec<(&'static str, PathBuf)> {
    sdk::programs_in(&["toy"], &sdk::on_path())
}

/// The `toy` the project uses: the one the user chose, else the first on the PATH.
fn used(cx: &Cx, project: &Path) -> Result<PathBuf> {
    let args = json!({ "project": project, "kind": KIND });
    let bound = cx.call_service(REGISTRY, "bound", args, REGISTRY_TIMEOUT);
    let bound = bound.ok().and_then(|bound| sdk::program(&bound, "toy"));
    bound
        .or_else(|| Some(installed().into_iter().next()?.1))
        .ok_or_else(|| Error::new("toy.missing"))
}

/// The run configuration for the program in the file at `path`, below the project's folder.
fn configuration(project: &Path, path: &Path) -> Option<Value> {
    let file = path.strip_prefix(project).ok()?;
    let name = path.file_name()?.to_string_lossy();
    Some(json!({ "name": name, "options": { "file": file } }))
}

/// The lines with a program: those that begin with `main`.
fn places(text: &str) -> Vec<Value> {
    let lines = text.lines().enumerate();
    lines
        .filter(|(_, line)| line.starts_with("main"))
        .map(|(line, _)| json!({ "line": line, "name": "main" }))
        .collect()
}

impl Plugin for Toy {
    /// `implementation` is the `impl` of the contribution in plugin.toml.
    fn call_extension(
        &self,
        cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        let text = |name: &str| args[name].as_str().unwrap_or_default();
        let project = Path::new(text("project"));
        match (implementation, method) {
            ("sdk", "detect") => Ok(sdk::answer(KIND, &installed(), &describe)),
            ("sdk", "remoteOptions" | "listRemote" | "resolve") => {
                PACKAGES.answer(method, &args).unwrap_or(Ok(Value::Null))
            }
            ("sdk", "requirements") => {
                // `.toy-version` holds the version the project asks for.
                let asked = wanted::pinned(project, &[".toy-version"], 2);
                let own = || Some(describe(&used(cx, project).ok()?)?.version);
                Ok(wanted::answer(KIND, asked, own))
            }
            ("sdk", "verify") => {
                let missing = || Error::new("toy.not-here").with("path", text("dir"));
                let program = chosen(Path::new(text("dir")), &["toy"]).ok_or_else(missing)?;
                let found = describe(&program).ok_or_else(missing)?;
                Ok(json!({ "toolchain": found.toolchain(KIND, "") }))
            }
            ("program", "places") => Ok(json!({ "places": places(text("text")) })),
            ("program", "produce") => {
                Ok(configuration(project, Path::new(text("path"))).unwrap_or(Value::Null))
            }
            // Asked before the run, so that the user is told and not a program that is not there.
            ("program", "sdk") => used(cx, project).map(|_| Value::Null),
            ("program", "launch") => {
                let file = &args["configuration"]["options"]["file"];
                let toy = used(cx, project)?;
                Ok(json!({ "command": toy, "args": ["run", file], "cwd": project }))
            }
            _ => Err(Error::new("plugin.extension.unsupported").with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
