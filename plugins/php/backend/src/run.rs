//! How the IDE runs PHP files, the server PHP brings, and tests.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_classes::{Decl, File, Kind};
use devforge_process_sdk::test_folder::TestFolder;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::read;
use crate::runner;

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
pub struct ServerOptions {
    pub address: String,
    pub folder: String,
    pub router: String,
    pub interpreter_options: Vec<String>,
    pub environment: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TestOptions {
    pub file: String,
    /// The only test of the file to run.
    pub test: String,
    pub folder: String,
    pub phpunit: String,
    pub arguments: Vec<String>,
    pub environment: Vec<String>,
}

fn variables(entries: &[String]) -> Result<Map<String, Value>> {
    let mut env = Map::new();
    for entry in entries.iter().map(|e| e.trim()).filter(|e| !e.is_empty()) {
        match entry.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => {
                env.insert(name.trim().to_string(), json!(value));
            }
            _ => return Err(Error::new("php.environment-invalid").with("entry", entry)),
        }
    }
    Ok(env)
}

/// How the IDE runs a file.
pub fn script(project: &Path, options: &ScriptOptions, php: &Path) -> Result<Value> {
    let mut args = options.interpreter_options.clone();
    args.push(project.join(options.file.trim()).display().to_string());
    args.extend(options.arguments.iter().cloned());
    Ok(json!({
        "command": php,
        "args": args,
        "env": variables(&options.environment)?,
        "cwd": project.join(options.working_directory.trim()),
    }))
}

/// How the IDE serves a folder.
pub fn server(project: &Path, options: &ServerOptions, php: &Path) -> Result<Value> {
    let address = match options.address.trim() {
        "" => "localhost:8000",
        address => address,
    };
    let folder = project.join(options.folder.trim());
    let mut args = options.interpreter_options.clone();
    args.extend(["-S".into(), address.into(), "-t".into()]);
    args.push(folder.display().to_string());
    let router = options.router.trim();
    if !router.is_empty() {
        args.push(project.join(router).display().to_string());
    }
    Ok(json!({
        "command": php,
        "args": args,
        "env": variables(&options.environment)?,
        "cwd": folder,
    }))
}

/// The folders from that of `path` up to `project`.
fn above<'a>(project: &'a Path, path: &'a Path) -> impl Iterator<Item = &'a Path> {
    path.ancestors()
        .skip(1)
        .take_while(move |dir| dir.starts_with(project))
}

/// Where the tests of the file at `path` run: the nearest folder with a configuration.
fn tests_folder<'a>(project: &'a Path, path: &'a Path) -> &'a Path {
    let configured = |dir: &&Path| {
        [
            "phpunit.xml",
            "phpunit.xml.dist",
            "phpunit.dist.xml",
            "composer.json",
        ]
        .iter()
        .any(|name| dir.join(name).is_file())
    };
    above(project, path).find(configured).unwrap_or(project)
}

/// PHPUnit for tests in `folder`: the one chosen, that of the project, or that on the `PATH`.
fn phpunit(project: &Path, folder: &Path, own: &str) -> Result<PathBuf> {
    let own = own.trim();
    if !own.is_empty() {
        let program = project.join(own);
        return if program.is_file() {
            Ok(program)
        } else {
            Err(Error::new("php.program-not-found").with("path", program.display().to_string()))
        };
    }
    let inner = folder.join("inner");
    let brought = above(project, &inner).map(|dir| dir.join("vendor/bin/phpunit"));
    let mut all = brought.chain(devforge_native::chosen::on_path(&[
        "phpunit",
        "phpunit.phar",
    ]));
    all.find(|program| program.is_file())
        .ok_or_else(|| Error::new("php.phpunit-missing"))
}

/// `text` as a pattern that only it matches.
fn quoted(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if "\\^$.*+?()[]{}|/#-".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// How the IDE runs tests; `only` are the ids of those to run again.
pub fn tests(
    project: &Path,
    options: &TestOptions,
    only: &[String],
    php: &Path,
    own: &Path,
) -> Result<Value> {
    let file = options.file.trim();
    let path = (!file.is_empty()).then(|| project.join(file));
    let folder = match (options.folder.trim(), &path) {
        ("", Some(path)) if path.is_dir() => {
            tests_folder(project, &path.join("inner")).to_path_buf()
        }
        ("", Some(path)) => tests_folder(project, path).to_path_buf(),
        (folder, _) => project.join(folder),
    };
    let mut args = vec![
        runner::COMMAND.to_string(),
        project.display().to_string(),
        php.display().to_string(),
        phpunit(project, &folder, &options.phpunit)?
            .display()
            .to_string(),
        "--teamcity".into(),
    ];
    let names: Vec<String> = if only.is_empty() {
        let test = options.test.trim();
        let one = (!test.is_empty()).then(|| format!("::{}( with data set .*)?$", quoted(test)));
        one.into_iter().collect()
    } else {
        // `\Shop\OrderTest::testTotal`, or a class.
        let one = |id: &String| {
            let id = id.trim_start_matches('\\');
            let end = if id.contains("::") {
                "( with data set .*)?$"
            } else {
                "::"
            };
            format!("^{}{end}", quoted(id))
        };
        only.iter().map(one).collect()
    };
    if !names.is_empty() {
        args.extend(["--filter".into(), format!("/{}/", names.join("|"))]);
    }
    args.extend(options.arguments.iter().cloned());
    if only.is_empty() {
        args.extend(path.map(|path| path.display().to_string()));
    }
    Ok(json!({
        "command": own,
        "args": args,
        "env": variables(&options.environment)?,
        "cwd": folder,
    }))
}

/// `path` from `base`, with `/`.
fn relative(base: &Path, path: &Path) -> Option<String> {
    let inner = path.strip_prefix(base).ok()?.components();
    let parts: Vec<_> = inner.map(|c| c.as_os_str().to_string_lossy()).collect();
    Some(parts.join("/"))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// What tells a test, as [`runner`] says it too.
pub fn location(path: &Path, class: &str, test: &str) -> Value {
    json!({ "file": path, "class": class.trim_start_matches('\\'), "test": test })
}

fn is_test_class(file: &File, decl: &Decl) -> bool {
    let tests = |name: &str| name.ends_with("Test") || name.ends_with("TestCase");
    decl.kind == Kind::Class
        && !file.name(decl).ends_with("TestCase")
        && (file.name(decl).ends_with("Test") || decl.bases.iter().any(|base| tests(base)))
}

fn is_test(file: &File, decl: &Decl) -> bool {
    decl.kind == Kind::Method
        && !decl.hidden
        && !decl.guarded
        && (file.name(decl).starts_with("test")
            || decl.attributes.iter().any(|name| name == "Test")
            || decl.doc.lines().any(|line| line.trim() == "@test"))
}

/// The classes and methods of `file` that are tests: the line, the class and the method.
fn found(file: &File) -> Vec<(usize, &Decl, Option<&Decl>)> {
    let line = |decl: &Decl| file.text[..decl.name.start].matches('\n').count();
    let mut all = Vec::new();
    for (index, class) in file.decls.iter().enumerate() {
        if !is_test_class(file, class) {
            continue;
        }
        all.push((line(class), class, None));
        let inner = file.decls.iter().filter(|decl| decl.parent == Some(index));
        all.extend(
            inner
                .filter(|d| is_test(file, d))
                .map(|d| (line(d), class, Some(d))),
        );
    }
    all
}

/// The lines of the file at `path` that begin a test.
pub fn test_places(path: &Path, text: &str) -> Vec<Value> {
    let file = read::read(path, text);
    let all = found(&file).into_iter();
    all.map(|(line, class, test)| {
        let name = test.map_or("", |test| file.name(test));
        let shown = if name.is_empty() {
            file.name(class)
        } else {
            name
        };
        json!({ "line": line, "name": shown, "location": location(path, &class.full, name) })
    })
    .collect()
}

/// A configuration of the test at `line` of the file at `path`, or of all of it.
pub fn produce_test(project: &Path, path: &Path, text: &str, line: usize) -> Option<Value> {
    let file = read::read(path, text);
    let all = found(&file);
    let (_, class, _) = all.first()?;
    let test = all
        .iter()
        .find(|(at, ..)| *at == line)
        .and_then(|(.., test)| *test);
    let name = file.name(test.unwrap_or(class));
    let mut options = json!({ "file": relative(project, path)? });
    if test.is_some() {
        options["test"] = json!(name);
    }
    Some(json!({ "name": name, "options": options }))
}

/// A configuration of the tests in a folder.
pub fn produce_folder(folder: &TestFolder) -> Option<Value> {
    if !folder.has(|path, text| !found(&read::read(path, text)).is_empty()) {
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
    let missing = || Error::new("php.test-not-found");
    let path = Path::new(location["file"].as_str().ok_or_else(missing)?);
    let text = std::fs::read_to_string(path).map_err(|_| missing())?;
    let file = read::read(path, &text);
    let class = location["class"].as_str().unwrap_or_default();
    let test = location["test"].as_str().unwrap_or_default();
    let of = |decl: &Decl| match decl.parent {
        Some(parent) => file.decls[parent].full == class && file.name(decl) == test,
        None => test.is_empty() && decl.full == class,
    };
    let decl = file
        .decls
        .iter()
        .find(|decl| of(decl))
        .ok_or_else(missing)?;
    let line = text[..decl.name.start].matches('\n').count() + 1;
    Ok(json!({ "path": path, "line": line }))
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
