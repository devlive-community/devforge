//! Running a project's Python: files and modules, with the interpreter of the project; and how
//! debugpy debugs what is run.

use std::net::TcpListener;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::interpreter::{Find, Installed, choose};
use crate::source;

/// The options of a configuration that runs a file or a module.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScriptOptions {
    pub file: String,
    pub module: String,
    pub arguments: Vec<String>,
    pub interpreter: String,
    pub interpreter_options: Vec<String>,
    pub working_directory: String,
    pub environment: Vec<String>,
}

/// A Python program to run.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub interpreter: PathBuf,
    /// The options of the interpreter itself.
    pub options: Vec<String>,
    /// The file, or `-m` and the module, and the program's arguments.
    pub args: Vec<String>,
    pub env: Map<String, Value>,
    pub cwd: PathBuf,
}

/// The variables written as `NAME=value`, and those every program gets.
pub fn variables(entries: &[String]) -> Result<Map<String, Value>> {
    let mut env = Map::new();
    // What is printed is shown at once, and in UTF-8 on every system.
    env.insert("PYTHONUNBUFFERED".into(), json!("1"));
    env.insert("PYTHONIOENCODING".into(), json!("utf-8"));
    for entry in entries.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        match entry.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => return Err(Error::new("python.environment-invalid").with("entry", entry)),
        }
    }
    Ok(env)
}

/// What a configuration runs; `own` is the interpreter chosen in the settings.
pub fn script(
    project: &Path,
    options: &ScriptOptions,
    own: &str,
    find: &Find<'_>,
) -> Result<Program> {
    let (file, module) = (options.file.trim(), options.module.trim());
    let cwd = project.join(options.working_directory.trim());
    let path = project.join(file);
    let (start, mut args) = match (file.is_empty(), module.is_empty()) {
        (false, true) => (
            path.parent().unwrap_or(project),
            vec![path.display().to_string()],
        ),
        (true, false) => (cwd.as_path(), vec!["-m".into(), module.to_string()]),
        _ => return Err(Error::new("python.file-or-module")),
    };
    args.extend(options.arguments.iter().cloned());
    let own = Some(options.interpreter.trim())
        .filter(|chosen| !chosen.is_empty())
        .unwrap_or(own);
    let mut env = variables(&options.environment)?;
    // A file in a folder of the project imports what is in the project, too.
    if !env.contains_key("PYTHONPATH") {
        let inherited = std::env::var_os("PYTHONPATH").unwrap_or_default();
        let paths = std::iter::once(project.to_path_buf())
            .chain(std::env::split_paths(&inherited))
            .filter(|path| !path.as_os_str().is_empty());
        if let Ok(paths) = std::env::join_paths(paths) {
            env.insert("PYTHONPATH".into(), json!(paths.to_string_lossy()));
        }
    }
    Ok(Program {
        interpreter: choose(project, start, own, find)?,
        options: options.interpreter_options.clone(),
        args,
        env,
        cwd,
    })
}

impl Program {
    fn answer(self, between: Vec<String>) -> Value {
        let args: Vec<String> = [self.options, between, self.args].concat();
        json!({
            "command": self.interpreter,
            "args": args,
            "env": self.env,
            "cwd": self.cwd,
        })
    }

    /// How the IDE runs it.
    pub fn launch(self) -> Value {
        self.answer(Vec::new())
    }

    /// How the IDE debugs it with the debugpy in the folder `debugpy`; frames of the file
    /// `hidden`, which started it, are left out.
    pub fn debug(
        mut self,
        has: &Installed,
        debugpy: &Path,
        hidden: Option<&Path>,
    ) -> Result<Value> {
        let port = TcpListener::bind(("127.0.0.1", 0))
            .and_then(|listener| listener.local_addr())
            .map_err(|e| crate::tools::io_error(&e))?
            .port();
        if has.version >= (3, 11) {
            // Else breakpoints in modules Python has built in are missed, which debugpy warns of.
            self.options.push("-Xfrozen_modules=off".into());
        }
        let between = vec![
            debugpy.display().to_string(),
            "--listen".into(),
            format!("127.0.0.1:{port}"),
            "--wait-for-client".into(),
        ];
        let rules: Vec<Value> = hidden
            .map(|path| json!({ "path": path, "include": false }))
            .into_iter()
            .collect();
        Ok(json!({
            "request": "attach",
            "arguments": {
                "port": port,
                "justMyCode": true,
                // A process started by the program would wait for a debugger of its own.
                "subProcess": false,
                "redirectOutput": false,
                "rules": rules,
            },
            "launch": self.answer(between),
        }))
    }
}

/// `path` from the project's folder, with `/`.
pub fn relative(project: &Path, path: &Path) -> Option<String> {
    let inner = path.strip_prefix(project).ok()?;
    let parts: Vec<String> = inner
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(parts.join("/"))
}

fn is_python(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending == "py")
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// The line of the file at `path` that starts what it runs.
pub fn places(path: &Path, text: &str) -> Vec<Value> {
    if !is_python(path) {
        return Vec::new();
    }
    let main = source::read(path, text).main;
    main.map(|line| json!({ "line": line, "name": name(path) }))
        .into_iter()
        .collect()
}

/// A configuration running the file at `path`.
pub fn produce(project: &Path, path: &Path) -> Option<Value> {
    if !is_python(path) {
        return None;
    }
    let file = relative(project, path)?;
    Some(json!({ "name": name(path), "options": { "file": file } }))
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
