//! How the IDE runs Lua files and tests.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_classes::{File, TokenKind};
use devforge_process_sdk::test_folder::TestFolder;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::{programs, read};

/// Tells the test tree about each test.
const HANDLER: &str = include_str!("tests.lua");

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScriptOptions {
    pub file: String,
    pub arguments: Vec<String>,
    pub interpreter_options: Vec<String>,
    pub working_directory: String,
    pub environment: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TestOptions {
    pub file: String,
    /// The names of the groups and the test, as busted joins them.
    pub test: String,
    pub program: String,
    pub folder: String,
    pub arguments: Vec<String>,
    pub environment: Vec<String>,
}

/// The variables of a run; the programs beside `lua` are found first.
fn variables(entries: &[String], lua: &Path) -> Result<Map<String, Value>> {
    let mut env = Map::new();
    if let Some(folder) = lua.parent().filter(|folder| folder.is_absolute()) {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let folders = std::env::split_paths(&path).filter(|other| other != folder);
        let all: Vec<PathBuf> = std::iter::once(folder.to_path_buf())
            .chain(folders)
            .collect();
        let joined: Option<OsString> = std::env::join_paths(all).ok();
        if let Some(path) = joined {
            env.insert("PATH".into(), json!(path.to_string_lossy()));
        }
    }
    for entry in entries.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        match entry.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => return Err(Error::new("lua.environment-invalid").with("entry", entry)),
        }
    }
    Ok(env)
}

/// How the IDE runs a file.
pub fn script(project: &Path, options: &ScriptOptions, lua: &Path) -> Result<Value> {
    let mut args = options.interpreter_options.clone();
    args.push(project.join(options.file.trim()).display().to_string());
    args.extend(options.arguments.iter().cloned());
    Ok(json!({
        "command": lua,
        "args": args,
        "env": variables(&options.environment, lua)?,
        "cwd": project.join(options.working_directory.trim()),
    }))
}

/// Where the tests of the file at `path` run: the nearest folder with settings of busted, a
/// rockspec, or tests in `spec`.
fn tests_folder<'a>(project: &'a Path, path: &'a Path) -> &'a Path {
    let above = || {
        path.ancestors()
            .skip(1)
            .take_while(|dir| dir.starts_with(project))
    };
    let own = |dir: &&Path| {
        let rockspec = std::fs::read_dir(dir).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|entry| entry.path().extension().is_some_and(|e| e == "rockspec"))
        });
        rockspec || dir.join(".busted").is_file()
    };
    above()
        .find(own)
        .or_else(|| above().find(|dir| dir.join("spec").is_dir()))
        .unwrap_or(project)
}

/// `text` as a Lua pattern that only it matches.
fn quoted(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            out.push('%');
        }
        out.push(c);
    }
    out
}

/// How the IDE runs tests; `only` are the ids of those to run again, `data` is a folder of the
/// plugin.
pub fn tests(project: &Path, options: &TestOptions, only: &[String], data: &Path) -> Result<Value> {
    let failed = |e: std::io::Error| Error::new("lua.io").with("reason", e.to_string());
    std::fs::create_dir_all(data).map_err(failed)?;
    let handler = data.join("devforge_tests.lua");
    if std::fs::read_to_string(&handler).ok().as_deref() != Some(HANDLER) {
        std::fs::write(&handler, HANDLER).map_err(failed)?;
    }
    let file = options.file.trim();
    let path = (!file.is_empty()).then(|| project.join(file));
    let folder = match (options.folder.trim(), &path) {
        ("", Some(path)) if path.is_dir() => {
            tests_folder(project, &path.join("inner")).to_path_buf()
        }
        ("", Some(path)) => tests_folder(project, path).to_path_buf(),
        (folder, _) => project.join(folder),
    };
    let program = programs::busted(&options.program, project)?;
    let mut args = vec![format!("--output={}", handler.display())];
    match (only, options.test.trim()) {
        ([], "") => {}
        // A group is asked for by how its tests begin.
        ([], test) => args.push(format!("--filter=^{}", quoted(test))),
        (only, _) => args.extend(only.iter().map(|id| format!("--filter=^{}$", quoted(id)))),
    }
    args.extend(options.arguments.iter().cloned());
    args.extend(path.map(|path| path.display().to_string()));
    let env = variables(&options.environment, &program)?;
    Ok(json!({ "command": program, "args": args, "env": env, "cwd": folder }))
}

/// `path` from `base`, with `/`.
fn relative(base: &Path, path: &Path) -> Option<String> {
    let inner = path.strip_prefix(base).ok()?.components();
    let parts: Vec<_> = inner.map(|c| c.as_os_str().to_string_lossy()).collect();
    Some(parts.join("/"))
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// A test or what holds tests.
#[derive(Debug, Clone, PartialEq)]
struct Test {
    line: usize,
    name: String,
    /// What it is asked for by.
    asked: String,
    /// What tells it, as the handler says it too.
    location: Value,
}

fn line_of(file: &File, offset: usize) -> usize {
    file.text[..offset].matches('\n').count()
}

/// The groups and tests of busted: `describe("orders", function() … end)`.
fn found(path: &Path, text: &str) -> Vec<Test> {
    const GROUPS: &[&str] = &["describe", "context", "insulate", "expose"];
    const TESTS: &[&str] = &["it", "spec", "test"];
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if !name.contains("_spec") && !name.contains("_test") && !name.starts_with("test_") {
        return Vec::new();
    }
    let file = read::read(path, text);
    let mut all = Vec::new();
    // The groups around: where each ends, and its name.
    let mut around: Vec<(usize, String)> = Vec::new();
    for at in 0..file.tokens.len() {
        while around.last().is_some_and(|(end, _)| *end <= at) {
            around.pop();
        }
        let group = GROUPS.contains(&file.at(at));
        let named = (group || TESTS.contains(&file.at(at)))
            && file.is_word(at)
            && file.at(at + 1) == "("
            && file.kind(at + 2) == Some(TokenKind::Text)
            // A name made as it runs is not known here.
            && file.at(at + 3) == ","
            && !matches!(at.checked_sub(1).map(|before| file.at(before)), Some("." | ":" | "function"));
        if !named {
            continue;
        }
        let name = file
            .at(at + 2)
            .trim_matches(['"', '\'', '[', ']'])
            .to_string();
        let mut names: Vec<&str> = around.iter().map(|(_, name)| name.as_str()).collect();
        names.push(&name);
        all.push(Test {
            line: line_of(&file, file.span(at).start),
            name: name.clone(),
            asked: names.join(" "),
            location: json!({ "file": path, "names": names }),
        });
        if group {
            around.push((file.after(at + 1), name));
        }
    }
    all
}

/// The lines of the file at `path` that begin a test.
pub fn test_places(path: &Path, text: &str) -> Vec<Value> {
    let all = found(path, text).into_iter();
    all.map(|test| json!({ "line": test.line, "name": test.name, "location": test.location }))
        .collect()
}

/// A configuration of the test at `line` of the file at `path`, or of all of it.
pub fn produce_test(project: &Path, path: &Path, text: &str, line: usize) -> Option<Value> {
    let all = found(path, text);
    let file = relative(project, path)?;
    all.first()?;
    Some(match all.iter().find(|test| test.line == line) {
        Some(test) => {
            json!({ "name": test.name, "options": { "file": file, "test": test.asked } })
        }
        None => json!({ "name": file_name(path), "options": { "file": file } }),
    })
}

/// A configuration of the tests in a folder.
pub fn produce_folder(folder: &TestFolder) -> Option<Value> {
    let is_spec = |path: &Path| path.to_string_lossy().ends_with("_spec.lua");
    if !folder.has(|path, text| is_spec(path) && !found(path, text).is_empty()) {
        return None;
    }
    let name = folder.name()?;
    Some(json!({ "name": name, "options": { "file": name } }))
}

/// The line of the file at `path` that running it starts with.
pub fn script_places(path: &Path, text: &str) -> Vec<Value> {
    let line = read::starts(&read::read(path, text));
    let place = line.map(|line| json!({ "line": line, "name": file_name(path) }));
    place.into_iter().collect()
}

/// A configuration running the file at `path`.
pub fn produce_script(project: &Path, path: &Path, text: &str) -> Option<Value> {
    read::starts(&read::read(path, text))?;
    Some(json!({ "name": file_name(path), "options": { "file": relative(project, path)? } }))
}

/// Where the test at `location` is written.
pub fn locate(location: &Value) -> Result<Value> {
    let missing = || Error::new("lua.test-not-found");
    let path = Path::new(location["file"].as_str().ok_or_else(missing)?);
    let text = std::fs::read_to_string(path).map_err(|_| missing())?;
    let same = |test: &Test| test.location["names"] == location["names"];
    let test = found(path, &text)
        .into_iter()
        .find(same)
        .ok_or_else(missing)?;
    Ok(json!({ "path": path, "line": test.line + 1 }))
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
