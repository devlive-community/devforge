//! The Python a project runs with: the one the user chose, that of a virtual environment in
//! the project, else the one on the `PATH`.

use std::path::{Path, PathBuf};
use std::process::Command;

use devforge_base::{Error, Result};
use devforge_native::chosen::{self, chosen};
use serde::Deserialize;

/// The folders a virtual environment is usually in.
const ENVIRONMENTS: &[&str] = &[".venv", "venv", "env"];

/// What an interpreter is called.
pub const NAMES: &[&str] = &["python3", "python"];

/// Finds a program by its name.
pub type Find<'a> = dyn Fn(&str) -> Option<PathBuf> + 'a;

/// The program `name` on the `PATH`.
pub fn on_path(name: &str) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd"]
    } else {
        &[""]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| endings.iter().map(move |e| dir.join(format!("{name}{e}"))))
        .find(|candidate| candidate.is_file())
}

/// The virtual environment nearest to `start`, a folder of `project`.
pub fn environment(project: &Path, start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .take_while(|dir| dir.starts_with(project))
        .flat_map(|dir| ENVIRONMENTS.iter().map(move |name| dir.join(name)))
        .find(|dir| dir.join("pyvenv.cfg").is_file())
}

/// The interpreter of the virtual environment `environment`.
fn program(environment: &Path) -> PathBuf {
    if cfg!(windows) {
        environment.join("Scripts").join("python.exe")
    } else {
        environment.join("bin").join("python")
    }
}

/// The Python on the `PATH`.
pub fn installed(find: &Find<'_>) -> Option<PathBuf> {
    find("python3").or_else(|| find("python"))
}

/// Every interpreter for `project`, the one used first.
pub fn all(project: Option<&Path>) -> Vec<PathBuf> {
    let own = project
        .and_then(|project| environment(project, project))
        .map(|environment| program(&environment))
        .filter(|program| program.is_file());
    own.into_iter().chain(chosen::on_path(NAMES)).collect()
}

/// The interpreter for what is in `start`, a folder of `project`; `own` is the user's choice.
pub fn choose(project: &Path, start: &Path, own: &str, find: &Find<'_>) -> Result<PathBuf> {
    let own = own.trim();
    if !own.is_empty() {
        return chosen(&project.join(own), NAMES)
            .ok_or_else(|| Error::new("python.interpreter-not-found").with("path", own));
    }
    environment(project, start)
        .map(|environment| program(&environment))
        .filter(|program| program.is_file())
        .or_else(|| installed(find))
        .ok_or_else(|| Error::new("python.interpreter-missing"))
}

/// The folder of the packages installed in the virtual environment `environment`.
pub fn packages(environment: &Path) -> Option<PathBuf> {
    if cfg!(windows) {
        return Some(environment.join("Lib").join("site-packages")).filter(|dir| dir.is_dir());
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(environment.join("lib"))
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path().join("site-packages")))
        .filter(|dir| dir.is_dir())
        .collect();
    found.sort();
    found.pop()
}

/// What an interpreter has.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Installed {
    /// Its version, `[3, 12]`.
    pub version: (u32, u32),
    pub pytest: bool,
    /// The folder of its debugpy.
    pub debugpy: Option<PathBuf>,
}

const ASK: &str = "
import json, os, sys
try:
    from importlib.util import find_spec
    pytest, debugpy = find_spec('pytest'), find_spec('debugpy')
except ImportError:
    pytest = debugpy = None
where = debugpy and debugpy.origin and os.path.dirname(debugpy.origin)
print(json.dumps({'version': sys.version_info[:2], 'pytest': pytest is not None, 'debugpy': where or None}))
";

/// Asks `interpreter` what it has.
pub fn ask(interpreter: &Path) -> Result<Installed> {
    let failed = |reason: String| {
        Error::new("python.interpreter-failed")
            .with("path", interpreter.display().to_string())
            .with("reason", reason)
    };
    let output = Command::new(interpreter)
        .args(["-c", ASK])
        // Nothing of the project is imported by mistake.
        .current_dir(std::env::temp_dir())
        .output()
        .map_err(|e| failed(e.to_string()))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let last = text.lines().last().unwrap_or_default();
    serde_json::from_str(last).map_err(|e| {
        let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
        failed(if said.is_empty() { e.to_string() } else { said })
    })
}

#[cfg(test)]
#[path = "interpreter_test.rs"]
mod tests;
