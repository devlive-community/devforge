//! How the IDE runs projects and tests, and where in a file they are.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_classes::{Decl, File, Kind};
use devforge_native::lldb;
use devforge_process_sdk::test_folder::TestFolder;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::debugging::{self, Debugger};
use crate::project::nearest;
use crate::read;
use crate::runner;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProgramOptions {
    pub project: String,
    pub arguments: Vec<String>,
    pub configuration: String,
    pub working_directory: String,
    pub environment: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TestOptions {
    pub project: String,
    /// What tests to run, as `dotnet test --filter` takes it.
    pub filter: String,
    pub configuration: String,
    pub arguments: Vec<String>,
    pub environment: Vec<String>,
}

fn variables(entries: &[String]) -> Result<Map<String, Value>> {
    let mut env = Map::new();
    env.insert("DOTNET_NOLOGO".into(), json!("1"));
    for entry in entries.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        match entry.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => return Err(Error::new("csharp.environment-invalid").with("entry", entry)),
        }
    }
    Ok(env)
}

/// The project file or folder the user chose; it has to be there.
fn chosen(project: &Path, own: &str) -> Result<Option<String>> {
    let own = own.trim();
    if own.is_empty() {
        return Ok(None);
    }
    let path = project.join(own);
    if !path.exists() {
        let path = path.display().to_string();
        return Err(Error::new("csharp.project-not-found").with("path", path));
    }
    Ok(Some(path.display().to_string()))
}

/// How the IDE runs a project.
pub fn program(project: &Path, options: &ProgramOptions, dotnet: &Path) -> Result<Value> {
    let mut args: Vec<String> = vec!["run".into()];
    if let Some(chosen) = chosen(project, &options.project)? {
        args.extend(["--project".into(), chosen]);
    }
    let configuration = options.configuration.trim();
    if !configuration.is_empty() {
        args.extend(["--configuration".into(), configuration.into()]);
    }
    if !options.arguments.is_empty() {
        args.push("--".into());
        args.extend(options.arguments.iter().cloned());
    }
    Ok(json!({
        "command": dotnet,
        "args": args,
        "env": variables(&options.environment)?,
        "cwd": project.join(options.working_directory.trim()),
    }))
}

/// `launch`, of [`program`] or [`tests`], by the plugin's program `own` with `debugger` attached.
pub fn debugged(mut launch: Value, own: &Path, debugger: &Debugger) -> Value {
    let given = launch["args"].as_array().cloned().unwrap_or_default();
    let mut args = vec![
        json!(debugging::COMMAND),
        json!(debugger.port.to_string()),
        json!(debugger.program),
    ];
    if launch["command"] != json!(own) {
        args.push(launch["command"].take());
    }
    args.extend(given);
    launch["command"] = json!(own);
    launch["args"] = json!(args);
    lldb::answer(debugger.port, &launch)
}

/// `name` where a filter has a value.
fn escaped(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if "\\()&|=!~".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The filter for the test or class `name`; one with data has a name for each.
fn only(name: &str, class: bool) -> String {
    let name = escaped(name);
    if class {
        return format!("FullyQualifiedName~{name}.");
    }
    format!("FullyQualifiedName={name}|FullyQualifiedName~{name}\\(")
}

/// How the IDE runs tests; `ids` are those of the only ones to run again.
pub fn tests(
    project: &Path,
    options: &TestOptions,
    ids: &[String],
    dotnet: &Path,
    own: &Path,
) -> Result<Value> {
    let mut args = vec![
        runner::COMMAND.to_string(),
        project.display().to_string(),
        dotnet.display().to_string(),
        "test".into(),
    ];
    args.extend(chosen(project, &options.project)?);
    let configuration = options.configuration.trim();
    if !configuration.is_empty() {
        args.extend(["--configuration".into(), configuration.into()]);
    }
    let filter = if ids.is_empty() {
        options.filter.trim().to_string()
    } else {
        let one = |id: &String| match id.split_once("::") {
            Some((class, test)) => {
                let test = test.split('(').next().unwrap_or(test);
                only(&format!("{class}.{test}"), false)
            }
            None => only(id, true),
        };
        ids.iter().map(one).collect::<Vec<_>>().join("|")
    };
    if !filter.is_empty() {
        args.extend(["--filter".into(), filter]);
    }
    args.extend(options.arguments.iter().cloned());
    Ok(json!({
        "command": own,
        "args": args,
        "env": variables(&options.environment)?,
        "cwd": project,
    }))
}

/// `path` from `base`, with `/`.
fn relative(base: &Path, path: &Path) -> Option<String> {
    let inner = path.strip_prefix(base).ok()?.components();
    let parts: Vec<_> = inner.map(|c| c.as_os_str().to_string_lossy()).collect();
    Some(parts.join("/"))
}

/// What tells a test, as [`runner`] says it too.
pub fn location(project: &Path, class: &str, test: &str) -> Value {
    json!({ "project": project, "class": class, "test": test })
}

/// The attributes of tests, of xUnit, NUnit and MSTest.
const TESTS: &[&str] = &[
    "DataTestMethod",
    "Fact",
    "Test",
    "TestCase",
    "TestCaseSource",
    "TestMethod",
    "Theory",
];

/// The classes and methods of `file` that are tests: the line, the class and the method.
fn found(file: &File) -> Vec<(usize, &Decl, Option<&Decl>)> {
    let line = |decl: &Decl| file.text[..decl.name.start].matches('\n').count();
    let is_test = |decl: &&Decl| {
        let named = decl
            .attributes
            .iter()
            .any(|name| TESTS.contains(&name.as_str()));
        decl.kind == Kind::Method && named
    };
    let mut all = Vec::new();
    for (index, class) in file.decls.iter().enumerate() {
        let inner = file.decls.iter().filter(|decl| decl.parent == Some(index));
        let tests: Vec<&Decl> = inner.filter(is_test).collect();
        if !tests.is_empty() {
            all.push((line(class), class, None));
            all.extend(
                tests
                    .into_iter()
                    .map(|test| (line(test), class, Some(test))),
            );
        }
    }
    all
}

/// The lines of the file at `path` that begin a test.
pub fn test_places(project: &Path, path: &Path, text: &str) -> Vec<Value> {
    let file = read::read(path, text);
    let all = found(&file).into_iter();
    all.map(|(line, class, test)| {
        let name = test.map_or("", |test| file.name(test));
        let shown = if name.is_empty() {
            file.name(class)
        } else {
            name
        };
        json!({
            "line": line, "name": shown, "location": location(project, &class.full, name),
        })
    })
    .collect()
}

/// A configuration of the test at `line` of the file at `path`, or of all of its first class.
pub fn produce_test(project: &Path, path: &Path, text: &str, line: usize) -> Option<Value> {
    let file = read::read(path, text);
    let all = found(&file);
    let here = all.iter().find(|(at, ..)| *at == line).or(all.first())?;
    let (_, class, test) = here;
    let name = file.name(test.unwrap_or(class));
    let filter = match test {
        Some(_) => only(&format!("{}.{name}", class.full), false),
        None => only(&class.full, true),
    };
    let own = nearest(project, path)?;
    Some(json!({
        "name": name,
        "options": { "project": relative(project, &own)?, "filter": filter },
    }))
}

/// A configuration of the tests in a folder: of one project, or of its classes there.
pub fn produce_folder(folder: &TestFolder) -> Option<Value> {
    let mut classes = Vec::new();
    let mut project: Option<PathBuf> = None;
    for (own, tests) in folder.found(|path, text| {
        let file = read::read(path, text);
        let tests = found(&file).into_iter().filter(|(.., test)| test.is_none());
        let tests: Vec<String> = tests.map(|(_, class, _)| only(&class.full, true)).collect();
        let own = nearest(&folder.project, path).filter(|_| !tests.is_empty())?;
        Some((own, tests))
    }) {
        if *project.get_or_insert_with(|| own.clone()) != own {
            return None;
        }
        classes.extend(tests);
    }
    let own = project?;
    let whole = own
        .parent()
        .is_some_and(|dir| dir.starts_with(&folder.path));
    let filter = if whole {
        String::new()
    } else {
        classes.join("|")
    };
    Some(json!({
        "name": folder.name()?,
        "options": { "project": relative(&folder.project, &own)?, "filter": filter },
    }))
}

/// The line of the file at `path` that its program starts with, named by the project that runs;
/// none without a project file.
pub fn program_places(project: &Path, path: &Path, text: &str) -> Vec<Value> {
    let place = read::starts(path, text).and_then(|line| {
        let own = nearest(project, path)?;
        let name = own.file_stem()?.to_string_lossy();
        Some(json!({ "line": line, "name": name }))
    });
    place.into_iter().collect()
}

/// A configuration running the project of the file at `path`, which its program is in.
pub fn produce_program(project: &Path, path: &Path, text: &str) -> Option<Value> {
    read::starts(path, text)?;
    let own = nearest(project, path)?;
    let name = own.file_stem()?.to_string_lossy();
    Some(json!({ "name": name, "options": { "project": relative(project, &own)? } }))
}

/// Where in `file` the test at `location` is written.
pub fn locate(file: &File, location: &Value) -> Option<Value> {
    let class = location["class"].as_str()?;
    let test = location["test"].as_str().unwrap_or_default();
    let of = |decl: &&Decl| match decl.parent.filter(|_| !test.is_empty()) {
        Some(parent) => {
            file.decls[parent].full == class && file.name(decl) == test && decl.kind == Kind::Method
        }
        None => test.is_empty() && decl.kind.is_type() && decl.full == class,
    };
    let decl = file.decls.iter().find(of)?;
    let line = file.text[..decl.name.start].matches('\n').count() + 1;
    Some(json!({ "path": file.path, "line": line }))
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
