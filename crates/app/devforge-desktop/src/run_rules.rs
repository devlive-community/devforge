//! Run configuration types without code: rules in the manifest say which lines are tests or
//! programs and which command runs them, so that a language can be run with a manifest alone.
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.runConfigurationType"]]
//! id = "test"
//! title = "run.test"
//! places = [".toy"]                  # the files the rules are for
//! tests = true
//! folders = true
//!
//! [extensions."org.devlive.devforge.platform.runConfigurationType".rules]
//! root = ["toy.json"]                # runs in the nearest folder above the file with one of these
//! file = ["toy", "test", "{path}"]
//! folder = ["toy", "test", "{path}"]
//! lines = [{ pattern = '^test "(?<name>[^"]+)"', command = ["toy", "test", "{path}", "--only", "{name}"] }]
//! results = [
//!     { pattern = '^ok (?<name>.+)$', status = "passed" },
//!     { pattern = '^not ok (?<name>.+?)(?:: (?<message>.*))?$', status = "failed" },
//! ]
//! ```
//!
//! With `rules` a type has no `impl` and needs no `schema`: its configurations have a file or
//! folder, the test or program in it, arguments and variables. `lines` are tried in order on each
//! line of a file; the group `name` names what is there, or `name` of the rule, filled in. A line
//! without a `command` runs `file`. `file` runs the whole file: of a type of tests only when one
//! of its lines is one. `folder` runs a folder's (`folders = true`).
//!
//! In commands `{file}` is the file, or the folder, as an absolute path; `{path}` the same as seen
//! from the folder it runs in; `{line}` the line, counted from 1; any other name a group of the
//! line's pattern. `{name:regex}` escapes it for a runner that takes a regular expression. The
//! arguments of the configuration come last. The first word is a program of the search path, or a
//! path from the folder it runs in (`./gradlew`).
//!
//! `results` find the tests in what the program writes, one per line, for the tree of tests:
//! `name`, and `message` and `file` when the pattern has them; `status` is `passed`, `failed` or
//! `skipped`. A test is the same as the one at a line when their names are.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use regex::Regex;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::run_configurations::{FOLDER_TESTS, LAUNCH, LOCATE, PLACES, PRODUCE};

/// Longer lines are not looked at.
const LONGEST_LINE: usize = 4096;
/// The names every command may use.
const KNOWN: &[&str] = &["file", "path"];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    #[serde(default)]
    root: Vec<String>,
    #[serde(default)]
    file: Vec<String>,
    #[serde(default)]
    folder: Vec<String>,
    #[serde(default)]
    lines: Vec<LinePayload>,
    #[serde(default)]
    results: Vec<ResultPayload>,
    #[serde(default)]
    env: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LinePayload {
    pattern: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    command: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResultPayload {
    pattern: String,
    status: Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Outcome {
    Passed,
    Failed,
    Skipped,
}

#[derive(Debug)]
struct LineRule {
    pattern: Regex,
    name: String,
    command: Vec<String>,
}

/// What a type's manifest says instead of code.
#[derive(Debug)]
pub struct Rules {
    source: Value,
    tests: bool,
    root: Vec<String>,
    file: Vec<String>,
    folder: Vec<String>,
    lines: Vec<LineRule>,
    results: Vec<(Regex, Outcome)>,
    env: BTreeMap<String, String>,
}

impl PartialEq for Rules {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source && self.tests == other.tests
    }
}

impl Eq for Rules {}

/// Something to run at a line of a file.
struct Found {
    line: usize,
    name: String,
    values: BTreeMap<String, String>,
    rule: usize,
}

/// The names `word` has in braces.
fn names_in(word: &str) -> Vec<&str> {
    word.split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}'))
        .map(|(name, _)| name.strip_suffix(":regex").unwrap_or(name))
        .collect()
}

fn fill(word: &str, values: &BTreeMap<String, String>) -> String {
    let mut filled = String::new();
    let mut rest = word;
    while let Some((before, after)) = rest.split_once('{') {
        filled.push_str(before);
        let Some((name, after)) = after.split_once('}') else {
            filled.push('{');
            rest = after;
            continue;
        };
        let (key, escaped) = match name.strip_suffix(":regex") {
            Some(key) => (key, true),
            None => (name, false),
        };
        if let Some(value) = values.get(key) {
            if escaped {
                filled.push_str(&regex::escape(value));
            } else {
                filled.push_str(value);
            }
        }
        rest = after;
    }
    filled + rest
}

/// `command` uses only names there are.
fn known(command: &[String], groups: &[&str]) -> Result<(), String> {
    for name in command.iter().flat_map(|word| names_in(word)) {
        if !KNOWN.contains(&name) && !groups.contains(&name) {
            return Err(format!("nothing is called {{{name}}} here"));
        }
    }
    Ok(())
}

impl Rules {
    /// The rules `payload` holds, for a type that runs `tests` and those of `folders`; else what
    /// is wrong with them.
    pub fn read(payload: &Value, tests: bool, folders: bool) -> Result<Self, String> {
        let parsed: Payload = serde_json::from_value(payload.clone()).map_err(|e| e.to_string())?;
        if parsed.file.is_empty() && parsed.lines.is_empty() {
            return Err("rules need file or lines".into());
        }
        if folders != !parsed.folder.is_empty() {
            return Err("folders and the rule folder need each other".into());
        }
        if !parsed.results.is_empty() && !tests {
            return Err("results needs tests".into());
        }
        known(&parsed.file, &[])?;
        known(&parsed.folder, &[])?;
        let mut lines = Vec::new();
        for line in parsed.lines {
            let pattern = Regex::new(&line.pattern).map_err(|e| e.to_string())?;
            let mut groups: Vec<&str> = pattern.capture_names().flatten().collect();
            let name = line.name.unwrap_or_else(|| "{name}".into());
            if let Some(unknown) = names_in(&name).into_iter().find(|n| !groups.contains(n)) {
                return Err(format!("a line's pattern needs a group named {unknown}"));
            }
            groups.extend(["line", "name"]);
            known(&line.command, &groups)?;
            if line.command.is_empty() && parsed.file.is_empty() {
                return Err("a line needs a command when there is none for the file".into());
            }
            lines.push(LineRule {
                name,
                command: line.command,
                pattern,
            });
        }
        let mut results = Vec::new();
        for result in parsed.results {
            let pattern = Regex::new(&result.pattern).map_err(|e| e.to_string())?;
            if !pattern.capture_names().flatten().any(|n| n == "name") {
                return Err("a result's pattern needs a group named name".into());
            }
            results.push((pattern, result.status));
        }
        Ok(Self {
            source: payload.clone(),
            tests,
            root: parsed.root,
            file: parsed.file,
            folder: parsed.folder,
            lines,
            results,
            env: parsed.env,
        })
    }

    /// What a configuration of such a type holds, with texts of the platform.
    pub fn schema(&self) -> Value {
        let mut properties = json!({
            "file": { "type": "string", "default": "", "x-choices": "file",
                "title": "run.rules.file", "x-order": 1 },
            "arguments": { "type": "array", "items": { "type": "string" }, "default": [],
                "title": "run.command.arguments", "description": "run.command.argumentsHint",
                "x-order": 4 },
            "environment": { "type": "array", "items": { "type": "string" }, "default": [],
                "title": "run.command.environment",
                "description": "run.command.environmentHint", "x-order": 5 },
        });
        if !self.lines.is_empty() {
            properties["place"] = json!({ "type": "string", "default": "",
                "title": "run.rules.place", "description": "run.rules.placeHint", "x-order": 2 });
        }
        if !self.folder.is_empty() {
            properties["folder"] = json!({ "type": "string", "default": "",
                "x-choices": "directory", "title": "run.rules.folder",
                "description": "run.rules.folderHint", "x-order": 3 });
        }
        json!({ "type": "object", "properties": properties })
    }

    fn found(&self, text: &str) -> Vec<Found> {
        let mut found = Vec::new();
        for (number, line) in text.lines().enumerate() {
            if line.len() > LONGEST_LINE {
                continue;
            }
            let hit = self.lines.iter().enumerate().find_map(|(at, rule)| {
                let captures = rule.pattern.captures(line)?;
                Some((at, rule, captures))
            });
            let Some((rule, LineRule { pattern, name, .. }, captures)) = hit else {
                continue;
            };
            let mut values: BTreeMap<String, String> = pattern
                .capture_names()
                .flatten()
                .filter_map(|name| {
                    let value = captures.name(name)?.as_str();
                    Some((name.to_string(), value.to_string()))
                })
                .collect();
            let name = fill(name, &values).trim().to_string();
            if name.is_empty() {
                continue;
            }
            values.insert("name".into(), name.clone());
            values.insert("line".into(), (number + 1).to_string());
            found.push(Found {
                line: number,
                name,
                values,
                rule,
            });
        }
        found
    }

    /// Answers what the code of a type is asked (see [`crate::run_configurations`]).
    pub fn answer(&self, method: &str, params: &Value) -> Result<Value> {
        let path = |key: &str| PathBuf::from(params[key].as_str().unwrap_or_default());
        let text = params["text"].as_str().unwrap_or_default();
        let project = path("project");
        match method {
            PLACES => {
                let file = seen_from(&project, &path("path"));
                let places: Vec<Value> = self
                    .found(text)
                    .into_iter()
                    .map(|place| {
                        let location = self.tests.then(|| location(&file, &place.name));
                        json!({ "line": place.line, "name": place.name, "location": location })
                    })
                    .collect();
                Ok(json!({ "places": places }))
            }
            PRODUCE => {
                let path = path("path");
                let file = seen_from(&project, &path);
                let found = self.found(text);
                let line = params["line"].as_u64().unwrap_or_default();
                if let Some(place) = found.iter().find(|place| place.line as u64 == line) {
                    let options = json!({ "file": file, "place": place.name });
                    return Ok(json!({ "name": place.name, "options": options }));
                }
                if self.file.is_empty() || (self.tests && found.is_empty()) {
                    return Ok(Value::Null);
                }
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                Ok(json!({ "name": name, "options": { "file": file } }))
            }
            FOLDER_TESTS => {
                let files = params["files"].as_array().into_iter().flatten();
                let any = files.filter_map(Value::as_str).any(|file| {
                    let bytes = std::fs::read(file).unwrap_or_default();
                    !self.found(&String::from_utf8_lossy(&bytes)).is_empty()
                });
                let path = path("path");
                let folder = seen_from(&project, &path);
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let name = if folder == "." { &*name } else { &folder };
                Ok(if any {
                    json!({ "name": name, "options": { "folder": folder } })
                } else {
                    Value::Null
                })
            }
            LAUNCH => self.launch(&project, &params["configuration"], &params["tests"]),
            LOCATE => {
                let location = &params["location"];
                let missing = || Error::new("run.rules.place-missing");
                let file = location["file"].as_str().ok_or_else(missing)?;
                let name = location["name"].as_str().unwrap_or_default();
                let file = project.join(file);
                let place = self.place(&file, name)?;
                Ok(json!({ "path": file, "line": place.line + 1 }))
            }
            _ => Err(Error::new("run.unavailable")),
        }
    }

    /// What is called `name` in `file`.
    fn place(&self, file: &Path, name: &str) -> Result<Found> {
        let bytes = std::fs::read(file).map_err(|_| {
            Error::new("run.rules.file-missing").with("file", file.display().to_string())
        })?;
        self.found(&String::from_utf8_lossy(&bytes))
            .into_iter()
            .find(|place| place.name == name)
            .ok_or_else(|| {
                Error::new("run.rules.place-missing")
                    .with("name", name)
                    .with("file", file.display().to_string())
            })
    }

    fn launch(&self, project: &Path, configuration: &Value, tests: &Value) -> Result<Value> {
        let options = &configuration["options"];
        let option = |key: &str| options[key].as_str().unwrap_or_default().trim();
        let folder = !option("folder").is_empty();
        let named = option(if folder { "folder" } else { "file" });
        if named.is_empty() {
            return Err(Error::new("run.rules.no-file"));
        }
        let target = match named {
            "." => project.to_path_buf(),
            named => project.join(named),
        };
        if !target.exists() {
            return Err(
                Error::new("run.rules.file-missing").with("file", target.display().to_string())
            );
        }
        let start = if folder {
            Some(target.as_path())
        } else {
            target.parent()
        };
        let cwd = start
            .into_iter()
            .flat_map(Path::ancestors)
            .take_while(|above| above.starts_with(project))
            .find(|above| self.root.iter().any(|name| above.join(name).exists()))
            .unwrap_or(project);
        // One test to run again is run alone; several are with the others.
        let again = tests.as_array().filter(|tests| tests.len() == 1);
        let again = again.and_then(|tests| tests[0].as_str());
        let mut values = BTreeMap::new();
        let mut command = if folder { &self.folder } else { &self.file };
        let place = if folder {
            ""
        } else {
            again.unwrap_or(option("place"))
        };
        if !place.is_empty() {
            let place = self.place(&target, place)?;
            values = place.values;
            let own = &self.lines[place.rule].command;
            if !own.is_empty() {
                command = own;
            }
        }
        if command.is_empty() {
            return Err(Error::new("run.rules.no-place"));
        }
        values.insert("file".into(), target.display().to_string());
        let path = target.strip_prefix(cwd).unwrap_or(&target);
        let path = if path.as_os_str().is_empty() {
            ".".into()
        } else {
            path.display().to_string()
        };
        values.insert("path".into(), path);
        let mut words = command.iter().map(|word| fill(word, &values));
        let program = words.next().unwrap_or_default();
        // Elsewhere other programs are there.
        let program = if configuration["target"].is_null() {
            program_of(&program, cwd)?
        } else {
            program
        };
        let mut args: Vec<String> = words.collect();
        let strings = |key: &str| options[key].as_array().into_iter().flatten();
        args.extend(strings("arguments").filter_map(|a| Some(a.as_str()?.to_string())));
        let mut env = Map::new();
        for (name, value) in &self.env {
            env.insert(name.clone(), json!(fill(value, &values)));
        }
        for entry in strings("environment").filter_map(Value::as_str) {
            match entry.split_once('=') {
                Some((name, value)) if !name.trim().is_empty() => {
                    env.insert(name.trim().into(), json!(value));
                }
                _ => return Err(Error::new("run.command.environment-invalid").with("entry", entry)),
            }
        }
        Ok(json!({ "command": program, "args": args, "env": env, "cwd": cwd }))
    }

    /// Whether what its programs write tells of tests.
    pub fn reports(&self) -> bool {
        !self.results.is_empty()
    }

    /// The events (see [`crate::test_events`]) a line of output stands for; `file` is the one the
    /// tests are in, when they are all in one.
    pub fn events_of(&self, line: &str, file: Option<&str>) -> Vec<String> {
        if line.len() > LONGEST_LINE {
            return Vec::new();
        }
        let line = plain(line);
        let line = line.trim_end();
        let hit = self
            .results
            .iter()
            .find_map(|(pattern, status)| Some((pattern.captures(line)?, *status)));
        let Some((captures, status)) = hit else {
            return Vec::new();
        };
        let group = |name: &str| captures.name(name).map(|m| m.as_str().trim());
        let Some(name) = group("name").filter(|name| !name.is_empty()) else {
            return Vec::new();
        };
        let place = group("file").or(file).map(|file| location(file, name));
        let status = match status {
            Outcome::Passed => "passed",
            Outcome::Failed => "failed",
            Outcome::Skipped => "skipped",
        };
        let started = json!({ "event": "started", "id": name, "name": name, "kind": "test", "location": place });
        let finished = json!({ "event": "finished", "id": name, "status": status, "message": group("message") });
        vec![started.to_string(), finished.to_string()]
    }
}

/// The program `word` names: one of the search path, or a file seen from `cwd`.
fn program_of(word: &str, cwd: &Path) -> Result<String> {
    let endings: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    let missing = || Error::new("run.rules.program-missing").with("program", word);
    let folders: Vec<PathBuf> = if word.contains(['/', '\\']) {
        vec![cwd.to_path_buf()]
    } else {
        let path = devforge_base::programs::search_path()
            .map(std::ffi::OsStr::to_os_string)
            .or_else(|| std::env::var_os("PATH"))
            .ok_or_else(missing)?;
        std::env::split_paths(&path).collect()
    };
    folders
        .iter()
        .flat_map(|folder| {
            endings
                .iter()
                .map(move |end| folder.join(format!("{word}{end}")))
        })
        .find(|file| file.is_file())
        .map(|file| file.display().to_string())
        .ok_or_else(missing)
}

fn location(file: &str, name: &str) -> Value {
    json!({ "file": file, "name": name })
}

/// `path` as seen from `project`, with `/` on every system; `.` for the project itself.
fn seen_from(project: &Path, path: &Path) -> String {
    let parts: Vec<String> = path
        .strip_prefix(project)
        .unwrap_or(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

/// `line` without what colors it in a terminal.
fn plain(line: &str) -> String {
    let mut plain = String::with_capacity(line.len());
    let mut rest = line;
    while let Some((before, after)) = rest.split_once("\u{1b}[") {
        plain.push_str(before);
        let end = after.find(|c: char| c.is_ascii_alphabetic());
        rest = end.map_or("", |end| &after[end + 1..]);
    }
    plain + rest
}

#[cfg(test)]
#[path = "run_rules_test.rs"]
mod tests;
