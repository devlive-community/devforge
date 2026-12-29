//! How the IDE runs Ruby files and tests.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_classes::{Decl, File, Kind, TokenKind};
use devforge_process_sdk::test_folder::TestFolder;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::read;

/// Tells the test tree about each test.
const HELPER: &str = include_str!("tests.rb");

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScriptOptions {
    pub file: String,
    pub arguments: Vec<String>,
    pub interpreter_options: Vec<String>,
    pub working_directory: String,
    pub without_bundler: bool,
    pub environment: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TestOptions {
    pub file: String,
    /// `OrderTest#test_total`, `OrderTest`, or what RSpec calls an example or a group.
    pub test: String,
    pub framework: String,
    pub folder: String,
    pub without_bundler: bool,
    pub arguments: Vec<String>,
    pub environment: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framework {
    Minitest,
    TestUnit,
    Rspec,
}

/// The variables of a run; the programs beside `ruby` are found first.
fn variables(entries: &[String], ruby: &Path) -> Result<Map<String, Value>> {
    let mut env = Map::new();
    if let Some(folder) = ruby.parent().filter(|folder| folder.is_absolute()) {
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
            _ => return Err(Error::new("ruby.environment-invalid").with("entry", entry)),
        }
    }
    Ok(env)
}

/// The folders from that of `path` up to `project`.
fn above<'a>(project: &'a Path, path: &'a Path) -> impl Iterator<Item = &'a Path> {
    path.ancestors()
        .skip(1)
        .take_while(move |dir| dir.starts_with(project))
}

fn bundled(project: &Path, path: &Path) -> bool {
    above(project, path).any(|dir| dir.join("Gemfile").is_file())
}

/// How the IDE runs a file.
pub fn script(project: &Path, options: &ScriptOptions, ruby: &Path) -> Result<Value> {
    let path = project.join(options.file.trim());
    let mut args = options.interpreter_options.clone();
    if !options.without_bundler && bundled(project, &path) {
        args.push("-rbundler/setup".into());
    }
    args.push(path.display().to_string());
    args.extend(options.arguments.iter().cloned());
    Ok(json!({
        "command": ruby,
        "args": args,
        "env": variables(&options.environment, ruby)?,
        "cwd": project.join(options.working_directory.trim()),
    }))
}

/// Where the tests of the file at `path` run: the nearest folder with a project of its own.
fn tests_folder<'a>(project: &'a Path, path: &'a Path) -> &'a Path {
    let own = |dir: &&Path| {
        ["Gemfile", "Rakefile", ".rspec"]
            .iter()
            .any(|name| dir.join(name).is_file())
    };
    let beside = |dir: &&Path| ["test", "spec"].iter().any(|name| dir.join(name).is_dir());
    above(project, path)
        .find(own)
        .or_else(|| above(project, path).find(beside))
        .unwrap_or(project)
}

fn is_spec(path: &Path) -> bool {
    path.to_string_lossy().ends_with("_spec.rb")
}

/// What the tests are written with.
fn framework(options: &TestOptions, folder: &Path, path: Option<&Path>) -> Framework {
    match options.framework.as_str() {
        "minitest" => return Framework::Minitest,
        "test-unit" => return Framework::TestUnit,
        "rspec" => return Framework::Rspec,
        _ => {}
    }
    let Some(path) = path else {
        let only_specs = folder.join("spec").is_dir() && !folder.join("test").is_dir();
        return if only_specs {
            Framework::Rspec
        } else {
            Framework::Minitest
        };
    };
    if is_spec(path) {
        return Framework::Rspec;
    }
    // What the file requires, or the helper beside it.
    let helper = if path.is_dir() {
        path.join("test_helper.rb")
    } else {
        path.with_file_name("test_helper.rb")
    };
    let says = |path: &Path| {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        text.contains("test/unit") || text.contains("test-unit")
    };
    if says(path) || says(&helper) || says(&folder.join("test/test_helper.rb")) {
        Framework::TestUnit
    } else {
        Framework::Minitest
    }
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

/// The pattern for the tests `names`: `OrderTest#test_total`, or a class.
fn pattern(names: &[String], framework: Framework) -> String {
    let one = |name: &String| match (name.split_once('#'), framework) {
        // It knows no classes in names.
        (Some((_, test)), Framework::TestUnit) => format!("{}$", quoted(test)),
        (Some(_), _) => format!("{}$", quoted(name)),
        (None, _) => format!("{}#", quoted(name)),
    };
    let all: Vec<String> = names.iter().map(one).collect();
    format!("/^({})/", all.join("|"))
}

/// How the IDE runs tests; `only` are the ids of those to run again, `data` is a folder of the
/// plugin.
pub fn tests(
    project: &Path,
    options: &TestOptions,
    only: &[String],
    ruby: &Path,
    data: &Path,
) -> Result<Value> {
    let failed = |e: std::io::Error| Error::new("ruby.io").with("reason", e.to_string());
    std::fs::create_dir_all(data).map_err(failed)?;
    let helper = data.join("devforge_tests.rb");
    if std::fs::read_to_string(&helper).ok().as_deref() != Some(HELPER) {
        std::fs::write(&helper, HELPER).map_err(failed)?;
    }
    let helper = helper.display().to_string();
    let file = options.file.trim();
    let path = (!file.is_empty()).then(|| project.join(file));
    let folder = match (options.folder.trim(), &path) {
        ("", Some(path)) if path.is_dir() => {
            tests_folder(project, &path.join("inner")).to_path_buf()
        }
        ("", Some(path)) => tests_folder(project, path).to_path_buf(),
        (folder, _) => project.join(folder),
    };
    let framework = framework(options, &folder, path.as_deref());
    let bundler = !options.without_bundler && bundled(project, &folder.join("inner"));
    let test = options.test.trim();
    let mut env = variables(&options.environment, ruby)?;
    let mut args: Vec<String> = Vec::new();
    let shown = path.as_ref().map(|path| path.display().to_string());
    if framework == Framework::Rspec {
        args.push("-S".into());
        if bundler {
            args.extend(["bundle".into(), "exec".into()]);
        }
        args.extend(["rspec".into(), "--require".into(), helper]);
        args.extend(["--format".into(), "DevforgeTests::Formatter".into()]);
        args.extend(options.arguments.iter().cloned());
        if only.is_empty() {
            if !test.is_empty() {
                args.extend(["--example".into(), test.into()]);
            }
            args.extend(shown);
        } else {
            args.extend(only.iter().cloned());
        }
    } else {
        if bundler {
            args.push("-rbundler/setup".into());
        }
        for inner in ["lib", "test"] {
            if folder.join(inner).is_dir() {
                args.push(format!("-I{}", folder.join(inner).display()));
            }
        }
        args.push(format!("-r{helper}"));
        match shown {
            Some(path) if Path::new(&path).is_dir() => {
                let base = path.replace('\\', "\\\\").replace('\'', "\\'");
                args.extend([
                    "-e".into(),
                    format!(
                        "Dir.glob('**/{{*_test,test_*}}.rb', base: '{base}').sort.each {{ |it| \
                         require File.join('{base}', it) unless it.end_with?('test_helper.rb') }}"
                    ),
                    "--".into(),
                ]);
            }
            Some(path) => args.push(path),
            None => args.extend([
                "-e".into(),
                "Dir['test/**/{*_test,test_*}.rb'].sort.each { |it| require File.expand_path(it) \
                 unless it.end_with?('test_helper.rb') }"
                    .into(),
                "--".into(),
            ]),
        }
        let names = match (only, test) {
            ([], "") => Vec::new(),
            ([], test) => vec![test.to_string()],
            (only, _) => only.to_vec(),
        };
        if framework == Framework::TestUnit {
            args.push("--runner=devforge".into());
            // A class is asked for by its own option.
            for class in names.iter().filter(|name| !name.contains('#')) {
                args.push(format!("--testcase={class}"));
            }
        }
        let names: Vec<String> = names
            .into_iter()
            .filter(|name| framework == Framework::Minitest || name.contains('#'))
            .collect();
        if !names.is_empty() {
            args.push(format!("--name={}", pattern(&names, framework)));
        }
        args.extend(options.arguments.iter().cloned());
        let name = if framework == Framework::TestUnit {
            "test-unit"
        } else {
            "minitest"
        };
        env.insert("DEVFORGE_TESTS".into(), json!(name));
    }
    Ok(json!({ "command": ruby, "args": args, "env": env, "cwd": folder }))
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
    /// What tells it, as the helper says it too.
    location: Value,
}

fn line_of(file: &File, offset: usize) -> usize {
    file.text[..offset].matches('\n').count()
}

fn is_test_class(file: &File, decl: &Decl) -> bool {
    let tests = |name: &str| name.ends_with("Test") || name.ends_with("TestCase");
    decl.kind == Kind::Class && (tests(file.name(decl)) || decl.bases.iter().any(|b| tests(b)))
}

/// The classes with tests, and the tests: methods, or `test "adds" do` as Rails has it.
fn of_classes(path: &Path, file: &File) -> Vec<Test> {
    let mut all = Vec::new();
    for (index, class) in file.decls.iter().enumerate() {
        if !is_test_class(file, class) {
            continue;
        }
        let one = |offset: usize, test: &str| Test {
            line: line_of(file, offset),
            name: if test.is_empty() {
                file.name(class)
            } else {
                test
            }
            .to_string(),
            asked: if test.is_empty() {
                class.full.clone()
            } else {
                format!("{}#{test}", class.full)
            },
            location: json!({ "file": path, "class": class.full, "test": test }),
        };
        let methods = file.decls.iter().filter(|decl| {
            decl.parent == Some(index)
                && decl.kind == Kind::Method
                && file.name(decl).starts_with("test_")
        });
        let mut tests: Vec<Test> = methods
            .map(|decl| one(decl.name.start, file.name(decl)))
            .collect();
        for at in 0..file.tokens.len() {
            let start = file.span(at).start;
            let named = file.at(at) == "test"
                && file.kind(at + 1) == Some(TokenKind::Text)
                && file.at(at + 2) == "do";
            if named && file.around(start, |decl| decl.kind.is_type()) == Some(index) {
                let words = file.at(at + 1).trim_matches(['"', '\'']);
                let words: Vec<&str> = words.split_whitespace().collect();
                tests.push(one(start, &format!("test_{}", words.join("_"))));
            }
        }
        if !tests.is_empty() {
            all.push(one(class.name.start, ""));
            all.extend(tests);
        }
    }
    all
}

/// The groups and examples of RSpec: `describe Order do`, `it "adds" do`.
fn of_specs(path: &Path, file: &File) -> Vec<Test> {
    const GROUPS: &[&str] = &["describe", "context", "feature"];
    const EXAMPLES: &[&str] = &["it", "specify", "example", "scenario"];
    let mut all = Vec::new();
    // The groups around: where each ends, and its description.
    let mut around: Vec<(usize, String)> = Vec::new();
    for at in 0..file.tokens.len() {
        while around.last().is_some_and(|(end, _)| *end <= at) {
            around.pop();
        }
        let group = GROUPS.contains(&file.at(at));
        if !group && !EXAMPLES.contains(&file.at(at)) || !file.is_word(at) {
            continue;
        }
        let line = line_of(file, file.span(at).start);
        let mut name = Vec::new();
        let mut inner = at + 1;
        let mut whole = true;
        let mut tags = false;
        while inner < file.tokens.len()
            && !matches!(file.at(inner), "do" | "{")
            && line_of(file, file.span(inner).start) == line
        {
            match file.kind(inner) {
                Some(TokenKind::Text) if !tags && !file.at(inner).starts_with(':') => {
                    let text = file.at(inner);
                    whole &= !text.ends_with("#{");
                    name.push(text.trim_matches(['"', '\'']).to_string());
                }
                Some(TokenKind::Word)
                    if !tags && (name.is_empty() || file.at(inner - 1) == "::") =>
                {
                    let joined = file.at(inner - 1) == "::";
                    match name.last_mut().filter(|_| joined) {
                        Some(last) => last.push_str(&format!("::{}", file.at(inner))),
                        None => name.push(file.at(inner).to_string()),
                    }
                }
                // `it "adds", slow: true do`, `it "adds", :slow do`.
                Some(TokenKind::Text | TokenKind::Word) => tags = true,
                _ => {}
            }
            inner += 1;
        }
        // A name made as it runs is not known here.
        let end = file.after(inner);
        if !matches!(file.at(inner), "do" | "{") || end <= inner + 1 || name.is_empty() || !whole {
            continue;
        }
        let name = name.join(" ");
        let names: Vec<&str> = around
            .iter()
            .map(|(_, n)| n.as_str())
            .chain([name.as_str()])
            .collect();
        // `Order#total`, as RSpec joins them.
        let mut asked = String::new();
        for part in &names {
            if !asked.is_empty() && !part.starts_with(['#', '.']) {
                asked.push(' ');
            }
            asked.push_str(part);
        }
        all.push(Test {
            line,
            name: name.clone(),
            asked,
            location: json!({ "file": path, "names": names }),
        });
        if group {
            around.push((end, name));
        }
    }
    all
}

fn found(path: &Path, text: &str) -> Vec<Test> {
    let file = read::read(path, text);
    if is_spec(path) {
        of_specs(path, &file)
    } else {
        of_classes(path, &file)
    }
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
    let kinds: Vec<bool> = folder
        .found(|path, text| (!found(path, text).is_empty()).then(|| is_spec(path)))
        .collect();
    let first = kinds.first()?;
    let name = folder.name()?;
    let mut options = json!({ "file": name });
    if *first {
        options["framework"] = json!("rspec");
    }
    Some(json!({ "name": name, "options": options }))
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
    let missing = || Error::new("ruby.test-not-found");
    let path = Path::new(location["file"].as_str().ok_or_else(missing)?);
    let text = std::fs::read_to_string(path).map_err(|_| missing())?;
    let same = |test: &Test| {
        ["class", "test", "names"]
            .iter()
            .all(|key| test.location[key] == location[key])
    };
    let test = found(path, &text)
        .into_iter()
        .find(same)
        .ok_or_else(missing)?;
    Ok(json!({ "path": path, "line": test.line + 1 }))
}

#[cfg(test)]
#[path = "run_test.rs"]
mod tests;
