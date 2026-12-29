//! Running a project's Python tests with pytest, or with unittest, which comes with Python.
//! Both are run by `runner.py`, which tells the IDE's test tree about every test.
//!
//! A test's id is its file, its classes and its name, joined by `::` as pytest does.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::test_folder::TestFolder;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::interpreter::{Find, Installed, choose};
use crate::run::{Program, relative, variables};
use crate::source;

const RUNNER: &str = include_str!("runner.py");

/// The files at the top of what is tested together.
const TOPS: &[&str] = &[
    "pytest.ini",
    "pyproject.toml",
    "tox.ini",
    "setup.cfg",
    "setup.py",
];

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TestOptions {
    pub runner: String,
    /// The file, or folder, to test; all of the folder's when empty.
    pub file: String,
    /// The classes and the test, from the outermost.
    pub names: Vec<String>,
    pub folder: String,
    pub arguments: Vec<String>,
    pub interpreter: String,
    pub environment: Vec<String>,
}

/// What the runner says of a place, and [`places`] too, for the IDE to show how it went.
fn location(path: &Path, names: &[String]) -> Value {
    json!({ "path": path, "names": names })
}

fn is_python(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending == "py")
}

/// The lines of the file at `path` that have a class with tests or a test.
pub fn places(path: &Path, text: &str) -> Vec<Value> {
    if !is_python(path) {
        return Vec::new();
    }
    source::read(path, text)
        .tests
        .into_iter()
        .map(|test| {
            json!({
                "line": test.line,
                "name": test.names.join("."),
                "location": location(path, &test.names),
            })
        })
        .collect()
}

/// A configuration of the test at `line` of the file at `path`, or of all the file.
pub fn produce(project: &Path, path: &Path, text: &str, line: usize) -> Option<Value> {
    if !is_python(path) {
        return None;
    }
    let tests = source::read(path, text).tests;
    if tests.is_empty() {
        return None;
    }
    let file = relative(project, path)?;
    Some(match tests.into_iter().find(|test| test.line == line) {
        Some(test) => json!({
            "name": test.names.join("."),
            "options": { "file": file, "names": test.names },
        }),
        None => json!({
            "name": path.file_name().unwrap_or_default().to_string_lossy(),
            "options": { "file": file },
        }),
    })
}

/// A configuration of the tests in a folder.
pub fn produce_folder(folder: &TestFolder) -> Option<Value> {
    if !folder.has(|path, text| !source::read(path, text).tests.is_empty()) {
        return None;
    }
    let name = folder.name()?;
    Some(json!({ "name": name, "options": { "file": name } }))
}

/// Where the test at `location` is written.
pub fn locate(location: &Value) -> Result<Value> {
    let missing = || Error::new("python.test-not-found");
    let path = PathBuf::from(location["path"].as_str().ok_or_else(missing)?);
    let names: Vec<&str> = location["names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let text = std::fs::read_to_string(&path).map_err(|_| missing())?;
    let tests = source::read(&path, &text).tests;
    // A test the class has from another one is shown at the class.
    let line = (1..=names.len())
        .rev()
        .find_map(|most| tests.iter().find(|test| test.names == names[..most]))
        .map_or(0, |test| test.line);
    Ok(json!({ "path": path, "line": line + 1 }))
}

/// The script that runs tests, written to `data`.
pub fn runner(data: &Path) -> Result<PathBuf> {
    let io = |e: std::io::Error| crate::tools::io_error(&e);
    let file = data.join("runner.py");
    if std::fs::read_to_string(&file).ok().as_deref() != Some(RUNNER) {
        std::fs::create_dir_all(data).map_err(io)?;
        std::fs::write(&file, RUNNER).map_err(io)?;
    }
    Ok(file)
}

/// What a run is told besides its configuration.
#[derive(Debug, Clone, Copy)]
pub struct How<'a> {
    /// The ids of the only tests to run; all when empty.
    pub only: &'a [String],
    /// The script that runs them.
    pub runner: &'a Path,
    /// The interpreter chosen in the settings.
    pub interpreter: &'a str,
}

/// The folder the tests of `start` run in: the nearest that says how to test.
fn top(project: &Path, start: &Path) -> PathBuf {
    start
        .ancestors()
        .take_while(|dir| dir.starts_with(project))
        .find(|dir| TOPS.iter().any(|name| dir.join(name).is_file()))
        .unwrap_or(project)
        .to_path_buf()
}

/// What runs the tests of a configuration, and what its interpreter has, as `ask` tells.
pub fn program(
    project: &Path,
    options: &TestOptions,
    how: &How<'_>,
    find: &Find<'_>,
    ask: &dyn Fn(&Path) -> Result<Installed>,
) -> Result<(Program, Installed)> {
    let file = Some(options.file.trim())
        .filter(|file| !file.is_empty())
        .map(|file| project.join(file));
    let folder = options.folder.trim();
    let cwd = match (&file, folder.is_empty()) {
        (_, false) => project.join(folder),
        (Some(file), true) if file.is_dir() => top(project, file),
        (Some(file), true) => top(project, file.parent().unwrap_or(project)),
        (None, true) => project.to_path_buf(),
    };
    let own = Some(options.interpreter.trim())
        .filter(|chosen| !chosen.is_empty())
        .unwrap_or(how.interpreter);
    let start = file.as_deref().and_then(Path::parent).unwrap_or(&cwd);
    let interpreter = choose(project, start, own, find)?;
    let has = ask(&interpreter)?;
    let framework = match options.runner.as_str() {
        "pytest" if !has.pytest => {
            return Err(Error::new("python.pytest-missing")
                .with("interpreter", interpreter.display().to_string()));
        }
        "pytest" => "pytest",
        "unittest" => "unittest",
        _ if has.pytest => "pytest",
        _ => "unittest",
    };
    let targets: Vec<String> = if how.only.is_empty() {
        file.iter()
            .map(|file| {
                let mut id = file.display().to_string();
                for name in &options.names {
                    id.push_str("::");
                    id.push_str(name);
                }
                id
            })
            .collect()
    } else {
        how.only.to_vec()
    };
    let mut args = vec![
        how.runner.display().to_string(),
        framework.into(),
        targets.len().to_string(),
    ];
    args.extend(targets);
    args.extend(options.arguments.iter().cloned());
    let mut env = variables(&options.environment)?;
    env.insert("DEVFORGE_ROOT".into(), json!(project));
    let program = Program {
        interpreter,
        options: Vec::new(),
        args,
        env,
        cwd,
    };
    Ok((program, has))
}

#[cfg(test)]
#[path = "testing_test.rs"]
mod tests;
