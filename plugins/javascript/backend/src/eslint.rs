//! Checking files with the ESLint a project has installed, and its fixes.
//!
//! ESLint runs code of the project: its configuration, plugins and ESLint itself. So it runs
//! only in projects the user allowed (see [`crate::consent`]). It stays loaded between files:
//! [`Worker`] is a Node.js process that is asked for one file after another.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

const SCRIPT: &str = include_str!("eslint.js");
/// What an answer of the script starts with.
const MARK: &str = "\u{1}eslint ";
/// How long a file may take; the first one loads the configuration.
const PATIENCE: Duration = Duration::from_secs(60);
/// How many files' findings are kept for their fixes.
const KEPT: usize = 64;

const FLAT: &[&str] = &[
    "eslint.config.js",
    "eslint.config.mjs",
    "eslint.config.cjs",
    "eslint.config.ts",
    "eslint.config.mts",
    "eslint.config.cts",
];
const RC: &[&str] = &[
    ".eslintrc.js",
    ".eslintrc.cjs",
    ".eslintrc.yaml",
    ".eslintrc.yml",
    ".eslintrc.json",
    ".eslintrc",
];

/// The ESLint for a file: where it is installed, and the configuration it goes by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    /// The installed package.
    pub package: PathBuf,
    /// The folder of the configuration.
    pub folder: PathBuf,
    pub config: PathBuf,
    pub flat: bool,
}

/// The ESLint that checks `file` of `project`, if the project has one with a configuration.
pub fn setup(project: &Path, file: &Path) -> Option<Setup> {
    if file.components().any(|c| c.as_os_str() == "node_modules") {
        return None;
    }
    let above = || {
        file.ancestors()
            .skip(1)
            .take_while(|dir| dir.starts_with(project))
    };
    let named = |names: &[&str]| {
        above().find_map(|dir| names.iter().map(|n| dir.join(n)).find(|p| p.is_file()))
    };
    let (config, flat) = named(FLAT)
        .map(|config| (config, true))
        .or_else(|| named(RC).map(|config| (config, false)))
        .or_else(|| {
            above()
                .map(|dir| dir.join("package.json"))
                .find(|file| {
                    std::fs::read_to_string(file)
                        .ok()
                        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                        .is_some_and(|package| package.get("eslintConfig").is_some())
                })
                .map(|config| (config, false))
        })?;
    let folder = config.parent()?.to_path_buf();
    let package = folder
        .ancestors()
        .take_while(|dir| dir.starts_with(project))
        .map(|dir| dir.join("node_modules/eslint"))
        .find(|dir| dir.join("package.json").is_file())?;
    Some(Setup {
        package,
        folder,
        config,
        flat,
    })
}

/// What ESLint says about a place of a file; lines and columns from 1, in UTF-16.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    #[serde(default)]
    pub rule_id: Option<String>,
    #[serde(default)]
    pub severity: u8,
    pub message: String,
    #[serde(default)]
    pub line: Option<usize>,
    #[serde(default)]
    pub column: Option<usize>,
    #[serde(default)]
    pub end_line: Option<usize>,
    #[serde(default)]
    pub end_column: Option<usize>,
    #[serde(default)]
    pub fix: Option<Fix>,
}

/// A replacement of a range of UTF-16 units of the whole text.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Fix {
    pub range: (usize, usize),
    pub text: String,
}

#[derive(Debug, Deserialize)]
struct Answer {
    #[serde(default)]
    messages: Vec<Message>,
    #[serde(default)]
    error: Option<String>,
}

fn failed(reason: impl ToString) -> Error {
    Error::new("javascript.eslint-failed").with("reason", reason.to_string())
}

/// A running ESLint.
#[derive(Debug)]
struct Worker {
    child: Child,
    input: ChildStdin,
    answers: Receiver<String>,
    setup: Setup,
    /// When the configuration was written, as it was loaded.
    written: Option<SystemTime>,
}

fn written(config: &Path) -> Option<SystemTime> {
    std::fs::metadata(config).ok()?.modified().ok()
}

impl Worker {
    fn start(node: &Path, setup: &Setup) -> Result<Self> {
        let mut command = Command::new(node);
        command
            .arg("-e")
            .arg(SCRIPT)
            .arg(&setup.package)
            .arg(if setup.flat { "flat" } else { "rc" })
            .current_dir(&setup.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window.
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().map_err(failed)?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(failed("no pipes"));
        };
        let (send, answers) = channel();
        std::thread::Builder::new()
            .name("eslint-answers".into())
            .spawn(move || {
                for line in BufReader::new(output).lines().map_while(|line| line.ok()) {
                    if let Some(answer) = line.strip_prefix(MARK)
                        && send.send(answer.to_string()).is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(failed)?;
        Ok(Self {
            child,
            input,
            answers,
            setup: setup.clone(),
            written: written(&setup.config),
        })
    }

    fn fits(&mut self, setup: &Setup) -> bool {
        self.setup == *setup
            && self.written == written(&setup.config)
            && matches!(self.child.try_wait(), Ok(None))
    }

    fn ask(&mut self, file: &Path) -> Result<Vec<Message>> {
        writeln!(self.input, "{}", json!(file)).map_err(failed)?;
        self.input.flush().map_err(failed)?;
        let answer = self
            .answers
            .recv_timeout(PATIENCE)
            .map_err(|error| match error {
                RecvTimeoutError::Timeout => Error::new("javascript.eslint-slow"),
                RecvTimeoutError::Disconnected => failed("ESLint ended"),
            })?;
        let answer: Answer = serde_json::from_str(&answer).map_err(failed)?;
        match answer.error {
            Some(reason) => Err(failed(reason.lines().next().unwrap_or_default())),
            None => Ok(answer.messages),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A file as it was checked.
#[derive(Debug, Clone)]
struct Checked {
    text: String,
    messages: Vec<Message>,
}

/// The running ESLints by the folder of their configuration, and what they found.
#[derive(Debug, Default)]
pub struct Linters {
    workers: Mutex<HashMap<PathBuf, Arc<Mutex<Option<Worker>>>>>,
    checked: Mutex<HashMap<PathBuf, Checked>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Linters {
    /// The findings for `file`, as a file checker answers them.
    pub fn check(&self, node: &Path, setup: &Setup, file: &Path) -> Result<Value> {
        let text = std::fs::read_to_string(file).map_err(failed)?;
        let place = Arc::clone(lock(&self.workers).entry(setup.folder.clone()).or_default());
        let messages = {
            let mut worker = lock(&place);
            if !worker.as_mut().is_some_and(|worker| worker.fits(setup)) {
                // The old one ends before the new one starts.
                drop(worker.take());
                *worker = Some(Worker::start(node, setup)?);
            }
            let answer = match worker.as_mut() {
                Some(worker) => worker.ask(file),
                None => Err(failed("ESLint ended")),
            };
            if answer.is_err() {
                *worker = None;
            }
            answer?
        };
        let findings: Vec<Value> = messages.iter().filter_map(|m| finding(&text, m)).collect();
        let mut checked = lock(&self.checked);
        checked.remove(file);
        if messages.iter().any(|message| message.fix.is_some()) {
            if checked.len() >= KEPT {
                checked.clear();
            }
            checked.insert(file.to_path_buf(), Checked { text, messages });
        }
        Ok(json!({ "findings": findings }))
    }

    /// Ends every ESLint and forgets what they found.
    pub fn stop(&self) {
        lock(&self.workers).clear();
        lock(&self.checked).clear();
    }

    /// The fixes at `offset` of `text`: for each finding there, and for all of the file.
    pub fn fixes(&self, path: &Path, text: &str, offset: usize) -> Value {
        let checked = lock(&self.checked);
        // The places are those of the text that was checked.
        let Some(checked) = checked.get(path).filter(|checked| checked.text == text) else {
            return Value::Null;
        };
        let mut fixes: Vec<Value> = checked
            .messages
            .iter()
            .enumerate()
            .filter(|(_, m)| m.fix.is_some() && marks(text, m, offset))
            .map(|(index, m)| {
                let rule = m.rule_id.as_deref().unwrap_or("ESLint");
                json!({ "id": index.to_string(), "title": "eslint.fix", "params": { "rule": rule } })
            })
            .collect();
        if fixes.is_empty() {
            return Value::Null;
        }
        fixes.push(json!({ "id": ALL, "title": "eslint.fixAll", "params": {} }));
        json!({ "fixes": fixes })
    }

    /// The change that `fix` of [`Linters::fixes`] makes.
    pub fn fix(&self, path: &Path, text: &str, fix: &str) -> Value {
        let checked = lock(&self.checked);
        let Some(checked) = checked.get(path).filter(|checked| checked.text == text) else {
            return Value::Null;
        };
        let mut chosen: Vec<&Fix> = checked
            .messages
            .iter()
            .enumerate()
            .filter(|(index, _)| fix == ALL || fix == index.to_string())
            .filter_map(|(_, message)| message.fix.as_ref())
            .collect();
        chosen.sort_by_key(|fix| fix.range);
        let mut end = 0;
        let mut edits = Vec::new();
        for fix in chosen {
            // Of fixes that overlap the first is made, as ESLint does; saving finds the rest.
            if !edits.is_empty() && fix.range.0 <= end {
                continue;
            }
            end = fix.range.1;
            let (Some(from), Some(to)) = (byte_at(text, fix.range.0), byte_at(text, fix.range.1))
            else {
                continue;
            };
            let Some(old) = text.get(from..to) else {
                continue;
            };
            edits.push(json!({ "start": from, "end": to, "old": old, "text": fix.text }));
        }
        json!({
            "title": "eslint.fixAll",
            "titleParams": {},
            "changes": [{ "path": path, "kind": "edit", "edits": edits }],
            "conflicts": [],
        })
    }
}

/// The fix that makes all of a file's.
pub const ALL: &str = "all";

/// The byte of `text` at `unit` of its UTF-16 units.
fn byte_at(text: &str, unit: usize) -> Option<usize> {
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        if units >= unit {
            return (units == unit).then_some(byte);
        }
        units += c.len_utf16();
    }
    (units == unit).then_some(text.len())
}

/// The bytes of `text` that `message` is about.
fn span(text: &str, message: &Message) -> Option<std::ops::Range<usize>> {
    let at = |line: usize, column: usize| {
        let start = if line <= 1 {
            0
        } else {
            text.match_indices('\n').nth(line - 2)?.0 + 1
        };
        let row = text[start..].split('\n').next().unwrap_or_default();
        Some(start + byte_at(row, column.saturating_sub(1)).unwrap_or(row.len()))
    };
    let start = at(message.line?, message.column.unwrap_or(1))?;
    let end = match (message.end_line, message.end_column) {
        (Some(line), Some(column)) => at(line, column)?,
        _ => start,
    };
    Some(start..end.max(start))
}

fn marks(text: &str, message: &Message, offset: usize) -> bool {
    span(text, message).is_some_and(|span| span.start <= offset && offset <= span.end)
}

/// `message` as a finding of a file checker; `None` for one about no place, such as that the
/// file is ignored.
fn finding(text: &str, message: &Message) -> Option<Value> {
    let line = message.line.filter(|line| *line > 0)?;
    let span = span(text, message)?;
    let row = text[..span.start].rfind('\n').map_or(0, |at| at + 1);
    let marked = text[span.clone()]
        .split(['\r', '\n'])
        .next()
        .unwrap_or_default();
    let mut finding = json!({
        "line": line,
        "column": text[row..span.start].chars().count() + 1,
        "severity": if message.severity >= 2 { "error" } else { "warning" },
        "message": message.message,
        "source": "ESLint",
    });
    if !marked.is_empty() {
        finding["length"] = json!(marked.chars().count());
    }
    if let Some(rule) = &message.rule_id {
        finding["code"] = json!(rule);
    }
    Some(finding)
}

#[cfg(test)]
#[path = "eslint_test.rs"]
mod tests;
