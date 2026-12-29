//! Running a project's JavaScript tests with the runner it uses: Vitest or Jest as installed
//! in the project, or the one built into Node.js.
//!
//! The tests are read from a file's text ([`tests`]), to mark their lines and to run one. Each
//! runner is given `reporter.mjs`, which tells the IDE's test tree about every test. All three
//! choose tests by a pattern that the names of its suites and its own, joined by spaces, match.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_process_sdk::test_folder::TestFolder;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::run::{Find, environment, found, relative};

const REPORTER: &str = include_str!("reporter.mjs");

/// Between the parts of a test's id: its file, its suites and its name.
const NUL: char = '\0';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runner {
    Node,
    Vitest,
    Jest,
}

impl Runner {
    fn named(name: &str) -> Option<Self> {
        match name {
            "node" => Some(Self::Node),
            "vitest" => Some(Self::Vitest),
            "jest" => Some(Self::Jest),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Node => "node",
            Self::Vitest => "vitest",
            Self::Jest => "jest",
        }
    }

    /// Its program in an installed package, for Node.js to run.
    fn program(self) -> Option<&'static str> {
        match self {
            Self::Node => None,
            Self::Vitest => Some("node_modules/vitest/vitest.mjs"),
            Self::Jest => Some("node_modules/jest/bin/jest.js"),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TestOptions {
    pub runner: String,
    /// The file, or folder, to test; all of the folder's when empty.
    pub file: String,
    /// The suites and the test, from the outermost.
    pub names: Vec<String>,
    pub folder: String,
    pub arguments: Vec<String>,
    pub environment: Vec<String>,
}

/// A suite or a test in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Test {
    /// Counted from 0.
    pub line: usize,
    /// The suites around it and its own name.
    pub names: Vec<String>,
}

const CALLS: &[&str] = &["describe", "suite", "test", "it"];
const ENDINGS: &[&str] = &["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx"];

/// Whether the file at `path` is one of tests, by its name or what it imports.
pub fn has_tests(path: &Path, text: &str) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut parts = name.rsplit('.');
    if !parts.next().is_some_and(|ending| ENDINGS.contains(&ending)) {
        return false;
    }
    parts
        .next()
        .is_some_and(|kind| matches!(kind, "test" | "spec"))
        || path.components().any(|c| c.as_os_str() == "__tests__")
        || imported(text).is_some()
}

/// The runner whose functions the text imports.
fn imported(text: &str) -> Option<Runner> {
    let has = |module: &str| {
        ['"', '\'']
            .iter()
            .any(|q| text.contains(&format!("{q}{module}{q}")))
    };
    if has("node:test") {
        Some(Runner::Node)
    } else if has("vitest") {
        Some(Runner::Vitest)
    } else if has("@jest/globals") {
        Some(Runner::Jest)
    } else {
        None
    }
}

/// The end of the string that starts at `at` of `text` with `quote`.
fn string_end(text: &str, at: usize, quote: char) -> usize {
    let mut escaped = false;
    for (i, c) in text[at + 1..].char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '\n' if quote != '`' => return at + 1 + i,
            _ if c == quote => return at + 1 + i + 1,
            _ => {}
        }
    }
    text.len()
}

/// Whether a `/` after `before` starts a regular expression instead of dividing.
fn starts_regex(before: &str) -> bool {
    let before = before.trim_end();
    before.is_empty()
        || before.ends_with([
            '(', ',', '=', ':', '[', '!', '&', '|', '?', '{', '}', ';', '>',
        ])
        || before.ends_with("return")
}

fn unescaped(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => {}
            },
            _ => out.push(c),
        }
    }
    out
}

/// The suites and tests of the file whose text is `text`, which may be half written.
pub fn tests(text: &str) -> Vec<Test> {
    let mut found = Vec::new();
    // Open parentheses: whether each is that of a suite or test, whose name is then in `names`.
    let mut open: Vec<bool> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    // The line a call of `describe`, `it` … is on, until its name was read.
    let mut call: Option<usize> = None;
    let mut line = 0;
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let next = match c {
            '/' if rest.starts_with("//") => at + rest.find('\n').unwrap_or(rest.len()),
            '/' if rest.starts_with("/*") => at + rest.find("*/").map_or(rest.len(), |end| end + 2),
            '/' if starts_regex(&text[..at]) => {
                let mut class = false;
                let mut escaped = false;
                let end = rest[1..].char_indices().find(|(_, c)| {
                    let ends = !escaped && (*c == '\n' || *c == '/' && !class);
                    match c {
                        _ if escaped => {}
                        '[' => class = true,
                        ']' => class = false,
                        _ => {}
                    }
                    escaped = *c == '\\' && !escaped;
                    ends
                });
                at + end.map_or(rest.len(), |(i, c)| 1 + i + usize::from(c == '/'))
            }
            '"' | '\'' | '`' => string_end(text, at, c),
            '(' => {
                let inside = text[at + 1..].trim_start();
                let start = text.len() - inside.len();
                let quote = inside
                    .chars()
                    .next()
                    .filter(|c| matches!(c, '"' | '\'' | '`'));
                match (call, quote) {
                    (Some(line), Some(quote)) => {
                        let end = string_end(text, start, quote);
                        let raw = text
                            .get(start + 1..end.saturating_sub(1))
                            .unwrap_or_default();
                        names.push(unescaped(raw));
                        found.push(Test {
                            line,
                            names: names.clone(),
                        });
                        open.push(true);
                        call = None;
                    }
                    _ => open.push(false),
                }
                at + 1
            }
            ')' => {
                if open.pop() == Some(true) {
                    names.pop();
                }
                at + 1
            }
            _ if c.is_alphabetic() || matches!(c, '_' | '$') => {
                let end = rest
                    .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$')))
                    .map_or(text.len(), |end| at + end);
                let word = &text[at..end];
                let member = text[..at].ends_with('.');
                if CALLS.contains(&word) && !member && calls(&text[end..]) {
                    call = Some(line);
                } else if !member && open.last() != Some(&false) {
                    // Another word before the name: it was no call.
                    call = None;
                }
                end
            }
            ';' | '{' | '}' if open.last() != Some(&false) => {
                call = None;
                at + 1
            }
            _ => at + c.len_utf8(),
        };
        line += text[at..next].matches('\n').count();
        at = next;
    }
    found
}

/// Whether what follows a name of [`CALLS`] calls it: `(`, `.only(`, `.each`.
fn calls(after: &str) -> bool {
    after.starts_with(['(', '`'])
        || after
            .strip_prefix('.')
            .is_some_and(|more| more.starts_with(|c: char| c.is_ascii_lowercase()))
}

/// What a runner says of a place, and [`places`] too, for the IDE to show how it went.
fn location(path: &Path, names: &[String]) -> Value {
    json!({ "path": path, "names": names })
}

/// The lines of the file at `path` that have a suite or a test.
pub fn places(path: &Path, text: &str) -> Vec<Value> {
    if !has_tests(path, text) {
        return Vec::new();
    }
    let mut last = None;
    tests(text)
        .into_iter()
        // One mark for each line.
        .filter(|test| last.replace(test.line) != Some(test.line))
        .map(|test| {
            json!({
                "line": test.line,
                "name": test.names.last(),
                "location": location(path, &test.names),
            })
        })
        .collect()
}

/// A configuration of the test at `line` of the file at `path`, or of all the file.
pub fn produce(project: &Path, path: &Path, text: &str, line: usize) -> Option<Value> {
    if !has_tests(path, text) {
        return None;
    }
    let file = relative(project, path)?;
    let test = tests(text).into_iter().find(|test| test.line == line);
    Some(match test {
        Some(test) => json!({
            "name": test.names.last(),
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
    let runner = folder
        .found(|path, text| has_tests(path, text).then(|| imported(text)))
        .next()?;
    let name = folder.name()?;
    let mut options = json!({ "file": name });
    if let Some(runner) = runner {
        options["runner"] = json!(runner.name());
    }
    Some(json!({ "name": name, "options": options }))
}

/// The files with tests below `folder`, for Node.js, which takes no folders.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let (mut pending, mut found) = (vec![folder.to_path_buf()], Vec::new());
    while let Some(folder) = pending.pop() {
        let entries = std::fs::read_dir(&folder).into_iter().flatten().flatten();
        for entry in entries {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if entry.file_name() != "node_modules" {
                    pending.push(path);
                }
            } else if std::fs::read_to_string(&path).is_ok_and(|text| has_tests(&path, &text)) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Where the test at `location` is written.
pub fn locate(location: &Value) -> Result<Value> {
    let missing = || Error::new("javascript.test-not-found");
    let path = PathBuf::from(location["path"].as_str().ok_or_else(missing)?);
    let names: Vec<&str> = location["names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let text = std::fs::read_to_string(&path).map_err(|_| missing())?;
    let tests = tests(&text);
    // A test whose name is made while it runs is looked for by the suites around it.
    let line = (1..=names.len())
        .rev()
        .find_map(|most| tests.iter().find(|test| test.names == names[..most]))
        .map_or(0, |test| test.line);
    Ok(json!({ "path": path, "line": line + 1 }))
}

/// `name` as a pattern; what a runner fills in (`%i`, `$name`, `${name}`) may be anything.
fn pattern(name: &str) -> String {
    let mut out = String::new();
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek().copied()) {
            ('%', Some(next)) if next.is_ascii_alphabetic() || next == '#' => {
                chars.next();
                out.push_str(".*");
            }
            ('$', Some('{')) => {
                let _ = chars.by_ref().find(|c| *c == '}');
                out.push_str(".*");
            }
            ('$', Some(next)) if next.is_alphabetic() || next == '#' => {
                while chars
                    .next_if(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '#'))
                    .is_some()
                {}
                out.push_str(".*");
            }
            _ => {
                if "\\^$.*+?()[]{}|/".contains(c) {
                    out.push('\\');
                }
                out.push(c);
            }
        }
    }
    out
}

/// The pattern of the tests called `names`, each from its outermost suite, and what is in them.
fn chosen(names: &[Vec<String>]) -> String {
    let each: Vec<String> = names
        .iter()
        .map(|names| {
            names
                .iter()
                .map(|name| pattern(name))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    format!("^\\s*(?:{})(?: |$)", each.join("|"))
}

/// The runner for `file` and the folder it runs in.
fn runner(project: &Path, options: &TestOptions, file: Option<&Path>) -> Result<(Runner, PathBuf)> {
    let start = match file {
        Some(file) if file.is_dir() => file.to_path_buf(),
        Some(file) => file.parent().unwrap_or(project).to_path_buf(),
        None => project.join(options.folder.trim()),
    };
    let folders: Vec<&Path> = start
        .ancestors()
        .take_while(|dir| dir.starts_with(project))
        .collect();
    let package = folders
        .iter()
        .find(|dir| dir.join("package.json").is_file());
    let folder = if options.folder.trim().is_empty() {
        package.map_or(project, |dir| *dir).to_path_buf()
    } else {
        project.join(options.folder.trim())
    };
    let installed = |runner: Runner| {
        let program = runner.program();
        program.is_some_and(|program| folders.iter().any(|dir| dir.join(program).is_file()))
    };
    let runner = Runner::named(&options.runner)
        .or_else(|| imported(&std::fs::read_to_string(file?).ok()?))
        .or_else(|| {
            [Runner::Vitest, Runner::Jest]
                .into_iter()
                .find(|r| installed(*r))
        })
        .unwrap_or(Runner::Node);
    Ok((runner, folder))
}

/// `text` as a pattern that only it matches.
fn regex_of(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if "\\^$.*+?()[]{}|".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `path` as the address of a file, which Node.js takes on every system.
fn address(path: &Path) -> String {
    let mut out = String::from("file://");
    let path = path.display().to_string().replace('\\', "/");
    if !path.starts_with('/') {
        out.push('/');
    }
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/:._-~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The script `name`, written to `data`.
pub(crate) fn keep(data: &Path, name: &str, script: &str) -> Result<PathBuf> {
    let io = |e: std::io::Error| Error::new("javascript.io").with("reason", e.to_string());
    let file = data.join(name);
    if std::fs::read_to_string(&file).ok().as_deref() != Some(script) {
        std::fs::create_dir_all(data).map_err(io)?;
        std::fs::write(&file, script).map_err(io)?;
    }
    Ok(file)
}

/// What a run is told besides its configuration.
#[derive(Debug, Clone, Copy)]
pub struct How<'a> {
    /// The ids of the only tests to run; all when empty.
    pub only: &'a [String],
    /// Where the plugin keeps its files.
    pub data: &'a Path,
    /// Whether a debugger will come: the tests then run in one process.
    pub debug: bool,
}

/// How to run the tests of a configuration.
pub fn launch(
    project: &Path,
    options: &TestOptions,
    how: &How<'_>,
    find: &Find<'_>,
) -> Result<Value> {
    let file = Some(options.file.trim())
        .filter(|file| !file.is_empty())
        .map(|file| project.join(file));
    let mut files: Vec<PathBuf> = file.iter().cloned().collect();
    let mut names: Vec<Vec<String>> = Vec::new();
    let only = how.only;
    if only.is_empty() {
        names.extend((!options.names.is_empty()).then(|| options.names.clone()));
    } else {
        files.clear();
        let mut whole = false;
        for id in only {
            let mut parts = id.split(NUL).map(str::to_string);
            let file = PathBuf::from(parts.next().unwrap_or_default());
            if !files.contains(&file) {
                files.push(file);
            }
            let rest: Vec<String> = parts.collect();
            whole |= rest.is_empty();
            names.push(rest);
        }
        if whole {
            names.clear();
        }
    }
    let (runner, folder) = runner(project, options, files.first().map(PathBuf::as_path))?;
    let whole = files.first().filter(|file| file.is_dir()).cloned();
    if let (Some(whole), Runner::Node) = (&whole, runner) {
        files = files_in(whole);
        // Without a file Node.js would look for tests everywhere.
        if files.is_empty() {
            return Err(Error::new("javascript.test-not-found"));
        }
    }
    let reporter = keep(how.data, "reporter.mjs", REPORTER)?;
    let mut args: Vec<String> = Vec::new();
    if let Some(program) = runner.program() {
        let installed = folder
            .ancestors()
            .take_while(|dir| dir.starts_with(project))
            .map(|dir| dir.join(program))
            .find(|program| program.is_file())
            .ok_or_else(|| Error::new("javascript.runner-missing").with("runner", runner.name()))?;
        args.push(installed.display().to_string());
    }
    let pattern = (!names.is_empty()).then(|| chosen(&names));
    match runner {
        Runner::Node => {
            if !how.debug {
                args.push("--test".into());
            } else if files.len() != 1 {
                // Without `--test` Node.js runs one file, in its own process.
                return Err(Error::new("javascript.debug-one-file"));
            }
            args.push(format!("--test-reporter={}", address(&reporter)));
            args.extend(pattern.map(|p| format!("--test-name-pattern={p}")));
        }
        Runner::Vitest => {
            args.push("run".into());
            if how.debug {
                args.extend(["--no-file-parallelism".into(), "--testTimeout=0".into()]);
            }
            args.push(format!("--reporter={}", reporter.display()));
            args.extend(pattern.map(|p| format!("--testNamePattern={p}")));
        }
        Runner::Jest => {
            args.push(format!("--reporters={}", reporter.display()));
            if how.debug {
                // Jest has no way to say that a test may take forever.
                args.extend(["--runInBand".into(), "--testTimeout=86400000".into()]);
            }
            args.extend(pattern.map(|p| format!("--testNamePattern={p}")));
        }
    }
    args.extend(options.arguments.iter().cloned());
    if let (Some(whole), Runner::Vitest | Runner::Jest) = (&whole, runner) {
        // Both take a part of the paths, Jest as a pattern.
        let part = format!("{}{}", whole.display(), std::path::MAIN_SEPARATOR);
        args.push(if runner == Runner::Jest {
            regex_of(&part)
        } else {
            part
        });
        files.clear();
    }
    if runner == Runner::Jest && !files.is_empty() {
        args.push("--runTestsByPath".into());
    }
    args.extend(files.iter().map(|file| file.display().to_string()));
    let mut env = environment(&options.environment)?;
    env.insert("DEVFORGE_TESTS".into(), json!(runner.name()));
    env.insert("DEVFORGE_ROOT".into(), json!(project));
    Ok(json!({ "command": found(find, "node")?, "args": args, "env": env, "cwd": folder }))
}

#[cfg(test)]
#[path = "testing_test.rs"]
mod tests_test;
