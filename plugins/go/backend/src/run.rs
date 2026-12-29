//! How the IDE runs, tests and debugs the packages of a Go module.

use std::net::TcpListener;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::test_folder::TestFolder;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::runner;
use crate::source;

/// What Delve writes once the IDE can connect.
const READY: &str = "DAP server listening at";
/// Between the parts of a test's id: its package and its name.
pub const NUL: char = '\0';

/// The options of a configuration that runs a program.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProgramOptions {
    /// Where `go` runs, the folder of a module.
    pub folder: String,
    /// The package, or a file, from there.
    pub package: String,
    pub arguments: Vec<String>,
    pub build_flags: Vec<String>,
    pub environment: Vec<String>,
}

/// The options of a configuration that runs tests.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TestOptions {
    pub folder: String,
    pub package: String,
    /// The only test to run, `TestTotal` or `TestTotal/of nothing`.
    pub test: String,
    pub arguments: Vec<String>,
    pub environment: Vec<String>,
}

/// The programs to use.
#[derive(Debug, Clone, Copy)]
pub struct Programs<'a> {
    pub go: &'a Path,
    /// This plugin's own, which tells the test tree about tests.
    pub own: &'a Path,
    /// The `PATH` that has `go`, if it is not that of the IDE.
    pub path: Option<&'a str>,
    /// Its `GOROOT`, where that of the IDE's environment is another's.
    pub root: Option<&'a Path>,
}

fn variables(entries: &[String], programs: &Programs<'_>) -> Result<Map<String, Value>> {
    let mut env = Map::new();
    if let Some(path) = programs.path {
        env.insert("PATH".into(), json!(path));
    }
    if let Some(root) = programs.root {
        env.insert("GOROOT".into(), json!(root));
    }
    for entry in entries.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        match entry.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => return Err(Error::new("go.environment-invalid").with("entry", entry)),
        }
    }
    Ok(env)
}

fn or<'a>(text: &'a str, other: &'a str) -> &'a str {
    match text.trim() {
        "" => other,
        text => text,
    }
}

/// How the IDE runs a program.
pub fn program(project: &Path, options: &ProgramOptions, programs: &Programs<'_>) -> Result<Value> {
    let mut args = vec!["run".to_string()];
    args.extend(options.build_flags.iter().cloned());
    args.push(or(&options.package, ".").into());
    args.extend(options.arguments.iter().cloned());
    Ok(json!({
        "command": programs.go,
        "args": args,
        "env": variables(&options.environment, programs)?,
        "cwd": project.join(options.folder.trim()),
    }))
}

fn free_port() -> Result<u16> {
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|e| Error::new("go.io").with("reason", e.to_string()))
}

/// The answer to `debug`: Delve is started, and builds and starts what `arguments` say.
fn debugged(mut arguments: Value, port: u16, launch: Value) -> Value {
    // Beside the sources Delve would leave the program it builds when it is stopped.
    let program = std::env::temp_dir().join(format!("devforge-go-{port}"));
    arguments["request"] = json!("launch");
    arguments["port"] = json!(port);
    arguments["output"] = json!(program);
    json!({
        "request": "launch",
        "arguments": arguments,
        "launch": launch,
        "waitFor": READY,
    })
}

/// The package or file `package` of `folder`, which begins with `./` or names a file.
fn inside(folder: &Path, package: &str) -> PathBuf {
    match package.trim().trim_start_matches("./") {
        "" | "." => folder.to_path_buf(),
        inner => folder.join(inner),
    }
}

/// How the IDE debugs a program with the Delve at `delve`.
pub fn debug_program(
    project: &Path,
    options: &ProgramOptions,
    programs: &Programs<'_>,
    delve: &Path,
) -> Result<Value> {
    let folder = project.join(options.folder.trim());
    let port = free_port()?;
    Ok(debugged(
        json!({
            "mode": "debug",
            "program": inside(&folder, &options.package),
            "args": options.arguments,
            "buildFlags": options.build_flags,
            "cwd": folder,
            "dlvCwd": folder,
        }),
        port,
        json!({
            "command": delve,
            "args": ["dap", format!("--listen=127.0.0.1:{port}")],
            "env": variables(&options.environment, programs)?,
            "cwd": folder,
        }),
    ))
}

/// `text` as a pattern that only it matches.
fn quoted(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if "\\^$.*+?()[]{}|".contains(c) {
            out.push('\\');
        }
        // As Go names them.
        out.push(if c.is_whitespace() { '_' } else { c });
    }
    out
}

/// The pattern of the test `name`, a level for each part.
fn pattern(name: &str) -> String {
    let parts: Vec<String> = name
        .split('/')
        .map(|part| format!("^{}$", quoted(part)))
        .collect();
    parts.join("/")
}

/// The flags that choose the tests called `names`; `prefix` is before each flag's name.
fn choice(names: &[&str], prefix: &str) -> Vec<String> {
    let (measured, run): (Vec<&str>, Vec<&str>) =
        names.iter().partition(|name| name.starts_with("Benchmark"));
    let either = |names: &[&str]| -> String {
        let patterns: Vec<String> = names.iter().map(|name| pattern(name)).collect();
        patterns.join("|")
    };
    let mut flags = Vec::new();
    if !names.is_empty() {
        let run = if run.is_empty() {
            "^$".into()
        } else {
            either(&run)
        };
        flags.push(format!("-{prefix}run={run}"));
    }
    if !measured.is_empty() {
        flags.push(format!("-{prefix}bench={}", either(&measured)));
    }
    flags
}

/// The packages and the names of the tests to run: those with the ids `only`, else those of the
/// configuration.
fn chosen<'a>(options: &'a TestOptions, only: &'a [String]) -> (Vec<&'a str>, Vec<&'a str>) {
    if only.is_empty() {
        let test = options.test.trim();
        let names = Some(test).filter(|test| !test.is_empty());
        return (
            vec![or(&options.package, "./...")],
            names.into_iter().collect(),
        );
    }
    let mut packages = Vec::new();
    let mut names = Vec::new();
    for id in only {
        let (package, name) = id.split_once(NUL).unwrap_or((id, ""));
        if !packages.contains(&package) {
            packages.push(package);
        }
        // A package that was not built has no names to choose from.
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    (packages, names)
}

/// `launch` run by this plugin's own program, which tells the test tree about its tests.
fn told(
    programs: &Programs<'_>,
    project: &Path,
    mode: &str,
    package: &str,
    launch: (&Path, Vec<String>),
) -> (PathBuf, Vec<String>) {
    let (command, args) = launch;
    let mut all = vec![
        runner::COMMAND.to_string(),
        mode.into(),
        project.display().to_string(),
        programs.go.display().to_string(),
        package.into(),
        command.display().to_string(),
    ];
    all.extend(args);
    (programs.own.to_path_buf(), all)
}

/// How the IDE runs tests.
pub fn tests(
    project: &Path,
    options: &TestOptions,
    only: &[String],
    programs: &Programs<'_>,
) -> Result<Value> {
    let (packages, names) = chosen(options, only);
    let mut args = vec!["test".to_string(), "-json".into()];
    args.extend(choice(&names, ""));
    args.extend(options.arguments.iter().cloned());
    args.extend(packages.iter().map(ToString::to_string));
    let package = packages.join(" ");
    let (command, args) = told(programs, project, runner::GO, &package, (programs.go, args));
    Ok(json!({
        "command": command,
        "args": args,
        "env": variables(&options.environment, programs)?,
        "cwd": project.join(options.folder.trim()),
    }))
}

/// How the IDE debugs tests, of one package, which `find` finds by its import path.
pub fn debug_tests(
    project: &Path,
    options: &TestOptions,
    only: &[String],
    programs: &Programs<'_>,
    delve: &Path,
    find: &dyn Fn(&Path, &str) -> Option<PathBuf>,
) -> Result<Value> {
    let folder = project.join(options.folder.trim());
    let (packages, names) = chosen(options, only);
    let package = match packages[..] {
        [package] if !package.ends_with("...") => package,
        _ => return Err(Error::new("go.debug-one-package")),
    };
    let directory = if package.starts_with('.') {
        inside(&folder, package)
    } else {
        find(&folder, package)
            .ok_or_else(|| Error::new("go.package-not-found").with("package", package))?
    };
    let mut args = vec!["-test.v=test2json".to_string()];
    args.extend(choice(&names, "test."));
    let port = free_port()?;
    let listen = vec!["dap".to_string(), format!("--listen=127.0.0.1:{port}")];
    let (command, wrapped) = told(programs, project, runner::DELVE, package, (delve, listen));
    Ok(debugged(
        json!({
            "mode": "test",
            "program": directory,
            "args": args,
            // As `go test` does.
            "cwd": directory,
            "dlvCwd": folder,
            "buildFlags": options.arguments,
        }),
        port,
        json!({
            "command": command,
            "args": wrapped,
            "env": variables(&options.environment, programs)?,
            "cwd": folder,
        }),
    ))
}

/// `path` from `base`, with `/`.
fn relative(base: &Path, path: &Path) -> Option<String> {
    let parts: Vec<String> = path
        .strip_prefix(base)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(parts.join("/"))
}

/// Where the file at `path` runs: the options `folder`, the nearest above it with a `go.mod`,
/// and `package`; the file itself is the package when it is in no module.
fn place(project: &Path, path: &Path) -> Option<Map<String, Value>> {
    let directory = path.parent()?;
    let module = directory
        .ancestors()
        .take_while(|dir| dir.starts_with(project))
        .find(|dir| dir.join("go.mod").is_file());
    let (folder, package) = match module {
        Some(module) => {
            let inner = relative(module, directory)?;
            let package = if inner.is_empty() {
                ".".to_string()
            } else {
                format!("./{inner}")
            };
            (module, package)
        }
        None => (directory, path.file_name()?.to_string_lossy().into_owned()),
    };
    let mut options = Map::new();
    let folder = relative(project, folder)?;
    if !folder.is_empty() {
        options.insert("folder".into(), json!(folder));
    }
    options.insert("package".into(), json!(package));
    Some(options)
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn has_ending(path: &Path, ending: &str) -> bool {
    file_name(path).ends_with(ending)
}

fn main_line(path: &Path, text: &str) -> Option<usize> {
    if !has_ending(path, ".go") || has_ending(path, "_test.go") {
        return None;
    }
    let source = source::read(text);
    source.main.filter(|_| source.package == "main")
}

/// What a program in the folder of `path` is called.
fn program_name(path: &Path) -> String {
    path.parent().map(file_name).unwrap_or_default()
}

/// The line of the file at `path` that starts its program.
pub fn program_places(path: &Path, text: &str) -> Vec<Value> {
    main_line(path, text)
        .map(|line| json!({ "line": line, "name": program_name(path) }))
        .into_iter()
        .collect()
}

/// A configuration running the program the file at `path` is of.
pub fn produce_program(project: &Path, path: &Path, text: &str) -> Option<Value> {
    main_line(path, text)?;
    Some(json!({ "name": program_name(path), "options": place(project, path)? }))
}

/// What the runner says of a place, and [`test_places`] too, for the IDE to show how it went.
pub fn location(directory: &Path, test: &str) -> Value {
    json!({ "folder": directory, "test": test })
}

/// The lines of the file at `path` that declare a test.
pub fn test_places(path: &Path, text: &str) -> Vec<Value> {
    let Some(directory) = path.parent().filter(|_| has_ending(path, "_test.go")) else {
        return Vec::new();
    };
    source::read(text)
        .tests
        .into_iter()
        .map(|(line, name)| {
            json!({ "line": line, "name": name, "location": location(directory, &name) })
        })
        .collect()
}

/// A configuration of the test at `line` of the file at `path`, or of all its package.
pub fn produce_test(project: &Path, path: &Path, text: &str, line: usize) -> Option<Value> {
    if !has_ending(path, "_test.go") {
        return None;
    }
    let mut options = place(project, path)?;
    let tests = source::read(text).tests;
    let name = match tests.into_iter().find(|(at, _)| *at == line) {
        Some((_, name)) => {
            options.insert("test".into(), json!(name));
            name
        }
        None => program_name(path),
    };
    Some(json!({ "name": name, "options": options }))
}

/// A configuration of the tests in a folder.
pub fn produce_folder(folder: &TestFolder) -> Option<Value> {
    let mut files = folder.files.iter();
    files.find(|path| has_ending(path, "_test.go"))?;
    // The packages of a module, from this folder down.
    let mut options = place(&folder.project, &folder.path.join("inner.go"))?;
    let package = options["package"].as_str()?;
    if package.ends_with(".go") {
        return None;
    }
    options.insert("package".into(), json!(format!("{package}/...")));
    Some(json!({ "name": folder.name()?, "options": options }))
}

/// Where the test at `location` is written.
pub fn locate(location: &Value) -> Result<Value> {
    let missing = || Error::new("go.test-not-found");
    let folder = location["folder"].as_str().ok_or_else(missing)?;
    let test = location["test"].as_str().unwrap_or_default();
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|_| missing())?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| has_ending(path, "_test.go"))
        .collect();
    files.sort();
    files
        .iter()
        .find_map(|path| {
            let tests = source::read(&std::fs::read_to_string(path).ok()?).tests;
            // The package itself is shown at its first tests.
            let (line, _) = tests
                .into_iter()
                .find(|(_, name)| test.is_empty() || name == test)?;
            Some(json!({ "path": path, "line": line + 1 }))
        })
        .ok_or_else(missing)
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
