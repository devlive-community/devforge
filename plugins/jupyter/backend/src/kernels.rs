//! The kernels of this computer: the Python interpreters, which run one when they have
//! `ipykernel`, and those of other languages that Jupyter was told about (`kernel.json` files).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use devforge_native::sdk;
use serde::{Deserialize, Serialize};

/// The language a notebook that names none is in.
pub const PYTHON: &str = "python";
/// What an interpreter needs to run a kernel.
pub const IPYKERNEL: &str = "ipykernel";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Kernel {
    /// The interpreter, or the folder of its `kernel.json`.
    pub id: String,
    /// What Jupyter calls it, which notebooks keep.
    pub spec: String,
    pub name: String,
    pub language: String,
    /// Whether it can run: an interpreter without `ipykernel` cannot yet.
    pub ready: bool,
    /// The project's own, or the user's choice for all.
    pub preferred: bool,
    #[serde(skip)]
    pub argv: Vec<String>,
    #[serde(skip)]
    pub env: BTreeMap<String, String>,
}

const ASK: &str = "
import json, platform, sys
from importlib.util import find_spec
print(json.dumps({'version': platform.python_version(), 'ready': find_spec('ipykernel') is not None}))
";

#[derive(Debug, Deserialize)]
struct Said {
    version: String,
    ready: bool,
}

/// The kernel of the interpreter at `python`.
pub fn of_python(python: &Path) -> Option<Kernel> {
    let said = sdk::ask(python, &["-I", "-c", ASK])?;
    let said: Said = serde_json::from_str(said.lines().last()?).ok()?;
    let program = python.display().to_string();
    let run = [
        &program,
        "-m",
        "ipykernel_launcher",
        "-f",
        "{connection_file}",
    ];
    Some(Kernel {
        spec: "python3".into(),
        name: format!("Python {}", said.version),
        language: PYTHON.into(),
        ready: said.ready,
        argv: run.map(str::to_string).to_vec(),
        id: program.clone(),
        ..Kernel::default()
    })
}

#[derive(Debug, Deserialize)]
struct Spec {
    argv: Vec<String>,
    display_name: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    env: BTreeMap<String, String>,
}

/// Gives the value of an environment variable.
pub type Variable<'a> = dyn Fn(&str) -> Option<String> + 'a;

/// The folders Jupyter looks for kernels in, the first first.
pub(crate) fn folders(variable: &Variable<'_>) -> Vec<PathBuf> {
    let mut data: Vec<PathBuf> = Vec::new();
    if let Some(path) = variable("JUPYTER_PATH") {
        data.extend(std::env::split_paths(&path));
    }
    if let Some(own) = variable("JUPYTER_DATA_DIR") {
        data.push(own.into());
    }
    if cfg!(windows) {
        data.extend(variable("APPDATA").map(|dir| Path::new(&dir).join("jupyter")));
        data.extend(variable("PROGRAMDATA").map(|dir| Path::new(&dir).join("jupyter")));
    } else {
        if let Some(home) = variable("HOME").map(PathBuf::from) {
            data.push(home.join("Library/Jupyter"));
            data.push(home.join(".local/share/jupyter"));
        }
        for prefix in ["/usr/local", "/opt/homebrew", "/usr"] {
            data.push(Path::new(prefix).join("share/jupyter"));
        }
    }
    data.into_iter().map(|dir| dir.join("kernels")).collect()
}

/// The kernels `kernel.json` files in `folders` describe; of two with one name, the first.
pub fn of_specs(folders: &[PathBuf]) -> Vec<Kernel> {
    let mut found: Vec<Kernel> = Vec::new();
    for folder in folders {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let mut all: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
        all.sort();
        for dir in all {
            let text = std::fs::read_to_string(dir.join("kernel.json")).unwrap_or_default();
            let Ok(spec) = serde_json::from_str::<Spec>(&text) else {
                continue;
            };
            let name = dir.file_name().unwrap_or_default().to_string_lossy();
            // `python` alone is whichever interpreter Jupyter itself runs in, which is listed
            // as an interpreter.
            let program = spec.argv.first().map(Path::new);
            let vague = spec.language.eq_ignore_ascii_case(PYTHON)
                && program.is_none_or(|program| !program.is_absolute());
            if vague || found.iter().any(|known| known.spec == name) {
                continue;
            }
            let resources = dir.display().to_string();
            let argv = spec.argv.iter();
            found.push(Kernel {
                id: resources.clone(),
                spec: name.into_owned(),
                name: spec.display_name,
                language: spec.language.to_lowercase(),
                ready: program.is_some_and(|program| !program.is_absolute() || program.is_file()),
                preferred: false,
                argv: argv
                    .map(|arg| arg.replace("{resource_dir}", &resources))
                    .collect(),
                env: spec.env,
            });
        }
    }
    found
}

/// Every kernel: `preferred` interpreters first, then `others`, then those of `specs`.
pub fn all(preferred: &[PathBuf], others: &[PathBuf], specs: Vec<Kernel>) -> Vec<Kernel> {
    let mut programs: Vec<(&PathBuf, bool)> = Vec::new();
    for (list, own) in [(preferred, true), (others, false)] {
        for program in list {
            if programs.iter().all(|(known, _)| *known != program) {
                programs.push((program, own));
            }
        }
    }
    let asked: Vec<Option<Kernel>> = std::thread::scope(|scope| {
        let threads: Vec<_> = programs
            .iter()
            .map(|(program, own)| {
                let ask = move || {
                    Some(Kernel {
                        preferred: *own,
                        ..of_python(program)?
                    })
                };
                scope.spawn(ask)
            })
            .collect();
        let answers = threads
            .into_iter()
            .map(|thread| thread.join().ok().flatten());
        answers.collect()
    });
    let mut found: Vec<Kernel> = asked.into_iter().flatten().collect();
    // A kernel Jupyter was told about often is one of these interpreters.
    let own = specs.into_iter().filter(|spec| {
        let program = spec.argv.first();
        spec.language != PYTHON || found.iter().all(|known| known.argv.first() != program)
    });
    let own: Vec<Kernel> = own.collect();
    found.extend(own);
    found
}

/// The kernel for a notebook in `language` that names `spec`. Where the project has a Python of
/// its own, that one, also when it is not ready; else the first that can run.
pub fn choose<'k>(kernels: &'k [Kernel], language: &str, spec: &str) -> Option<&'k Kernel> {
    let language = if language.is_empty() {
        PYTHON
    } else {
        language
    };
    let mut fitting = kernels
        .iter()
        .filter(|k| k.language.eq_ignore_ascii_case(language));
    if language.eq_ignore_ascii_case(PYTHON) {
        let own = fitting.clone().find(|kernel| kernel.preferred);
        return own
            .or_else(|| fitting.clone().find(|kernel| kernel.ready))
            .or_else(|| fitting.next());
    }
    let named = kernels
        .iter()
        .find(|kernel| !spec.is_empty() && kernel.spec == spec);
    named.or_else(|| fitting.next())
}

/// The program that installs `ipykernel` for the interpreter at `python`.
pub fn install(python: &str) -> Command {
    let mut command = Command::new(python);
    command.args([
        "-m",
        "pip",
        "install",
        "--disable-pip-version-check",
        IPYKERNEL,
    ]);
    command
}

#[cfg(test)]
#[path = "kernels_test.rs"]
mod tests;
