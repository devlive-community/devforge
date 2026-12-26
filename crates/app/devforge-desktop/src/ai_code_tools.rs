//! The agent's tools that need what the IDE knows of the code and how the project runs: usages,
//! declarations and hierarchies of a name, refactorings of it, and the project's builds, tests
//! and run configurations.
//!
//! A name is given by its file and text (and the line it is on, when it is there more than
//! once). The language services answer for files in a window of the project, so a project no
//! window shows (a background task's worktree) has none of this: `ai.tool-no-window`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use devforge_ai::agent::{Risk, ToolSpec};
use devforge_ai::model::ToolDef;
use devforge_base::{CancellationToken, Error, Result};
use devforge_refactor::{ChangeSet, Operation, Severity};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ai_ide_tools::{Apply, Problem, clip, problem_lines, protected, told};
use crate::ai_paths::kept_home;
use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx, resolve};
use crate::test_events::{Kind, Node, Status};

/// The most places an answer lists.
const PLACES: usize = 200;
/// How long a run may take when the model says nothing, and at most.
const RUN_DEFAULT_SECONDS: u64 = 300;
const RUN_SECONDS: u64 = 1800;
/// How much of a failed test's trace is told.
const TRACE_LINES: usize = 12;
/// The failed tests told whole.
const FAILURES: usize = 20;

/// Which way to look from a type or a method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Callers,
    Callees,
    Supertypes,
    Subtypes,
}

/// Which place of a name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Declared {
    #[default]
    Definition,
    Implementation,
    TypeDefinition,
}

/// What is asked about the name at a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Question {
    Usages,
    Declared(Declared),
    /// The answer is `[{item, under: [item]}]`.
    Hierarchy(Direction),
    Rename(String),
    Move(PathBuf),
    SafeDelete,
    Inline,
}

/// What is run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    Configuration(String),
    /// The tests of a file, those at the 0-based line when one is given.
    Tests {
        path: PathBuf,
        text: String,
        line: Option<usize>,
    },
    Build,
    Check,
    /// A command line of the shell, in the project's root.
    Command {
        line: String,
        sandbox: devforge_ai::Sandbox,
    },
}

/// How a run stands or ended.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub id: u64,
    pub name: String,
    pub running: bool,
    /// Ended by the user or for taking too long.
    pub stopped: bool,
    pub exit_code: Option<i64>,
    pub error: Option<String>,
    pub output: String,
    pub tests: Vec<Node>,
}

/// Asks about the name at UTF-16 offset of a file of the project at the root.
pub type Ask =
    dyn Fn(&Path, &Path, usize, &Question, &CancellationToken) -> Result<Value> + Send + Sync;
/// Starts something and follows it for so long; what still runs then goes on, tests stopped.
pub type Run = dyn Fn(&Path, &Start, Duration, &CancellationToken) -> Result<Report> + Send + Sync;
/// The names and types of a project's run configurations.
pub type Configurations = dyn Fn(&Path) -> Vec<(String, String)> + Send + Sync;
/// How a run of a project stands.
pub type Look = dyn Fn(&Path, u64) -> Result<Report> + Send + Sync;
/// Ends a run of a project.
pub type Stop = dyn Fn(&Path, u64) -> Result<()> + Send + Sync;
/// The problems of a file, opened out of sight if need be; `None` when no language tells them.
/// Told to be patient, it waits for language support that is still starting.
pub type Check =
    dyn Fn(&Path, &Path, bool, &CancellationToken) -> Result<Option<Vec<Problem>>> + Send + Sync;

/// What the IDE lends these tools.
pub struct Code {
    pub ask: Box<Ask>,
    pub run: Box<Run>,
    pub configurations: Box<Configurations>,
    pub report: Box<Look>,
    pub stop: Box<Stop>,
    pub check: Box<Check>,
    pub apply: Box<Apply>,
}

impl std::fmt::Debug for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Code").finish_non_exhaustive()
    }
}

fn input<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T> {
    serde_json::from_value(value.clone())
        .map_err(|e| Error::new("ai.tool-input-invalid").with("reason", e.to_string()))
}

fn spec(name: &str, description: &str, risk: Risk, schema: Value) -> ToolSpec {
    ToolSpec {
        def: ToolDef {
            name: name.into(),
            description: description.into(),
            input_schema: schema,
        },
        risk,
    }
}

fn answer(text: String, files: Vec<String>) -> ToolAnswer {
    ToolAnswer {
        text,
        files,
        undo: None,
        ..ToolAnswer::default()
    }
}

/// A name in a file.
#[derive(Debug, Deserialize)]
struct Named {
    path: String,
    symbol: String,
    /// Counted from 1.
    #[serde(default)]
    line: Option<usize>,
}

/// The schema of [`Named`] with `more` properties, those of `required` needed too.
fn named_schema(more: Value, required: &[&str]) -> Value {
    let mut properties = json!({
        "path": { "type": "string", "minLength": 1 },
        "symbol": {
            "type": "string", "minLength": 1,
            "description": "The name as it is written there, without what qualifies it."
        },
        "line": {
            "type": "integer", "minimum": 1,
            "description": "The line it is on, when the file has the name more than once."
        }
    });
    if let (Some(all), Value::Object(more)) = (properties.as_object_mut(), more) {
        all.extend(more);
    }
    let needed: Vec<&str> = ["path", "symbol"].iter().chain(required).copied().collect();
    json!({
        "type": "object",
        "properties": properties,
        "required": needed,
        "additionalProperties": false
    })
}

/// Where `symbol` is in `text` as a whole word, in bytes: on `line` (from 1) or nearest to it,
/// else the first.
pub fn find_symbol(text: &str, symbol: &str, line: Option<usize>) -> Option<usize> {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let whole = |at: &usize| {
        let before = text[..*at].chars().next_back();
        let after = text[at + symbol.len()..].chars().next();
        let ends = |own: Option<char>, other: Option<char>| {
            !(own.is_some_and(part) && other.is_some_and(part))
        };
        ends(symbol.chars().next(), before) && ends(symbol.chars().next_back(), after)
    };
    if symbol.is_empty() {
        return None;
    }
    let mut found = text.match_indices(symbol).map(|(at, _)| at).filter(whole);
    match line {
        None => found.next(),
        Some(line) => {
            let line_of = |at: usize| text[..at].matches('\n').count() + 1;
            found.min_by_key(|at| line_of(*at).abs_diff(line))
        }
    }
}

impl Named {
    /// Its file, that relative to the project, and the UTF-16 offset of the name.
    fn place(&self, cx: &ToolCx<'_>) -> Result<(PathBuf, String, usize)> {
        let (file, relative) = resolve(cx, &self.path)?;
        let text = text_of(cx, &file, &relative)?;
        let at = find_symbol(&text, &self.symbol, self.line).ok_or_else(|| {
            Error::new("ai.tool-symbol-not-found")
                .with("symbol", self.symbol.as_str())
                .with("path", relative.as_str())
        })?;
        Ok((file, relative, text[..at].encode_utf16().count()))
    }
}

fn text_of(cx: &ToolCx<'_>, file: &Path, relative: &str) -> Result<String> {
    if let Some(text) = (cx.open_text)(file) {
        return Ok(text);
    }
    std::fs::read_to_string(file).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Error::new("ai.tool-not-found").with("path", relative),
        _ => Error::new("ai.tool-io")
            .with("path", relative)
            .with("reason", e.to_string()),
    })
}

/// `path:line` of a target the language services answered, relative inside the project; `None`
/// for a file that stays home.
fn told_place(cx: &ToolCx<'_>, target: &Value, files: &mut Vec<String>) -> Option<String> {
    let path = Path::new(target["path"].as_str()?);
    let line = target["range"]["start"]["line"].as_u64()? + 1;
    let Ok(relative) = path.strip_prefix(cx.root) else {
        // A library's: its name says enough.
        return Some(format!("{}:{line}", path.display()));
    };
    let relative = relative.to_string_lossy().replace('\\', "/");
    if kept_home(cx.ignore, cx.root, &relative) {
        return None;
    }
    if !files.contains(&relative) {
        files.push(relative.clone());
    }
    Some(format!("{relative}:{line}"))
}

fn places(cx: &ToolCx<'_>, found: &Value, none: &str) -> ToolAnswer {
    let mut files = Vec::new();
    let found = found.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut lines: Vec<String> = found
        .iter()
        .filter_map(|target| {
            let place = told_place(cx, target, &mut files)?;
            Some(match target["preview"].as_str() {
                Some(preview) => format!("{place}: {}", preview.trim()),
                None => place,
            })
        })
        .collect();
    let count = lines.len();
    if count > PLACES {
        lines.truncate(PLACES);
        lines.push(format!("(and {} more)", count - PLACES));
    }
    if lines.is_empty() {
        return answer(none.to_string(), files);
    }
    answer(lines.join("\n"), files)
}

/// Where a name is used.
pub struct FindUsages(pub Arc<Code>);

impl AgentTool for FindUsages {
    fn spec(&self) -> ToolSpec {
        spec(
            "find_usages",
            "Where a class, method, field, function or variable is used in the project, its \
             declaration included, as the language knows it: other things of the same name are \
             left out, unlike with a text search. Use it before changing a declaration.",
            Risk::Read,
            named_schema(json!({}), &[]),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let (file, _, offset) = input::<Named>(value)?.place(cx)?;
        let found = (self.0.ask)(cx.root, &file, offset, &Question::Usages, cx.token)?;
        Ok(places(cx, &found, NO_USAGES))
    }
}

const NO_USAGES: &str = "(no usages found; if the project was just opened, its language support \
may still be reading it: a text search tells more)";

/// Where a name is declared.
pub struct FindDeclaration(pub Arc<Code>);

#[derive(Deserialize)]
struct DeclarationInput {
    #[serde(flatten)]
    named: Named,
    #[serde(default)]
    kind: Declared,
}

impl AgentTool for FindDeclaration {
    fn spec(&self) -> ToolSpec {
        spec(
            "find_declaration",
            "Where the name used at a place is declared (definition, the default), what \
             implements it (implementation), or where its type is declared (typeDefinition).",
            Risk::Read,
            named_schema(
                json!({ "kind": {
                    "type": "string",
                    "enum": ["definition", "implementation", "typeDefinition"]
                } }),
                &[],
            ),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let DeclarationInput { named, kind } = input(value)?;
        let (file, _, offset) = named.place(cx)?;
        let question = Question::Declared(kind);
        let found = (self.0.ask)(cx.root, &file, offset, &question, cx.token)?;
        Ok(places(cx, &found, "(nothing found)"))
    }
}

/// Who calls a method, what it calls, and the types above and below one.
pub struct ShowHierarchy(pub Arc<Code>);

#[derive(Deserialize)]
struct HierarchyInput {
    #[serde(flatten)]
    named: Named,
    direction: Direction,
}

impl AgentTool for ShowHierarchy {
    fn spec(&self) -> ToolSpec {
        spec(
            "show_hierarchy",
            "The callers or callees of a method or function, or the supertypes or subtypes of \
             a class or interface, one level at a time.",
            Risk::Read,
            named_schema(
                json!({ "direction": {
                    "type": "string",
                    "enum": ["callers", "callees", "supertypes", "subtypes"]
                } }),
                &["direction"],
            ),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let HierarchyInput { named, direction } = input(value)?;
        let (file, _, offset) = named.place(cx)?;
        let question = Question::Hierarchy(direction);
        let found = (self.0.ask)(cx.root, &file, offset, &question, cx.token)?;
        let mut files = Vec::new();
        let mut lines = Vec::new();
        let named = |item: &Value| {
            let detail = item["detail"].as_str().filter(|d| !d.is_empty());
            let name = item["name"].as_str().unwrap_or_default();
            detail.map_or_else(|| name.to_string(), |detail| format!("{name} ({detail})"))
        };
        for root in found.as_array().into_iter().flatten() {
            lines.push(format!("{}:", named(&root["item"])));
            let under = root["under"].as_array().map(Vec::as_slice).unwrap_or(&[]);
            if under.is_empty() {
                lines.push("  (none)".into());
            }
            for item in under.iter().take(PLACES) {
                let place = match item.get("target").filter(|t| !t.is_null()) {
                    Some(target) => match told_place(cx, target, &mut files) {
                        Some(place) => format!(" {place}"),
                        None => continue,
                    },
                    None => String::new(),
                };
                let calls: Vec<String> = item["calls"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|call| told_place(cx, call, &mut files))
                    .collect();
                let calls = if calls.is_empty() {
                    String::new()
                } else {
                    format!("; calls at {}", calls.join(", "))
                };
                lines.push(format!("  {}{place}{calls}", named(item)));
            }
        }
        Ok(answer(
            if lines.is_empty() {
                "(nothing found)".into()
            } else {
                lines.join("\n")
            },
            files,
        ))
    }
}

/// Renames, moves, inlines or deletes a name with all that uses it.
pub struct RefactorSymbol(pub Arc<Code>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Action {
    Rename,
    Move,
    Inline,
    SafeDelete,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefactorInput {
    #[serde(flatten)]
    named: Named,
    action: Action,
    #[serde(default)]
    new_name: Option<String>,
    #[serde(default)]
    folder: Option<String>,
}

impl AgentTool for RefactorSymbol {
    fn spec(&self) -> ToolSpec {
        spec(
            "refactor_symbol",
            "Refactor a name in the whole project at once, as the language knows it: rename it \
             (newName) with every usage; move a class to another folder (folder, relative to \
             the project) with its imports; inline a variable or method where it is used; or \
             delete it if nothing uses it (safeDelete). Prefer it to editing each usage. Not \
             every language offers each.",
            Risk::Edit,
            named_schema(
                json!({
                    "action": {
                        "type": "string",
                        "enum": ["rename", "move", "inline", "safeDelete"]
                    },
                    "newName": { "type": "string", "minLength": 1 },
                    "folder": { "type": "string", "minLength": 1 }
                }),
                &["action"],
            ),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let RefactorInput {
            named,
            action,
            new_name,
            folder,
        } = input(value)?;
        let missing = |name: &str| Error::new("ai.tool-input-invalid").with("reason", name);
        let question = match action {
            Action::Rename => {
                Question::Rename(new_name.ok_or_else(|| missing("newName is needed"))?)
            }
            Action::Move => {
                let folder = folder.ok_or_else(|| missing("folder is needed"))?;
                Question::Move(resolve(cx, &folder)?.0)
            }
            Action::Inline => Question::Inline,
            Action::SafeDelete => Question::SafeDelete,
        };
        let (file, _, offset) = named.place(cx)?;
        let found = (self.0.ask)(cx.root, &file, offset, &question, cx.token)?;
        if let Some(problem) = found["problem"].as_str() {
            return Err(Error::new("ai.tool-refactor-refused").with("reason", problem));
        }
        if found["changeSet"].is_null() {
            return Err(Error::new("ai.tool-refactor-unsupported")
                .with("symbol", named.symbol.as_str())
                .with("path", named.path.as_str()));
        }
        let set: ChangeSet = serde_json::from_value(found["changeSet"].clone())
            .map_err(|e| Error::new("ai.tool-refactor-refused").with("reason", e.to_string()))?;
        // The same bounds as a change the model writes itself.
        let mut files = Vec::new();
        for change in &set.changes {
            let mut touched = vec![&change.path];
            if let Operation::Move { to } = &change.operation {
                touched.push(to);
            }
            for path in touched {
                let (file, relative) = resolve(cx, &path.to_string_lossy())?;
                protected(cx.root, &file, &relative)?;
                if !files.contains(&relative) {
                    files.push(relative);
                }
            }
        }
        if set.changes.is_empty() {
            return Ok(answer("Nothing to change.".into(), files));
        }
        let against: Vec<String> = set
            .conflicts
            .iter()
            .map(|c| serde_json::to_string(c).unwrap_or_default())
            .collect();
        // What a deletion is warned of are the usages it would leave behind.
        let refused = question == Question::SafeDelete
            || set.conflicts.iter().any(|c| c.severity == Severity::Error);
        if refused && !against.is_empty() {
            return Err(
                Error::new("ai.tool-refactor-refused").with("reason", clip(&against.join("\n")))
            );
        }
        let undo = (self.0.apply)(set)?;
        let mut text = format!("Changed {} file(s):\n{}", files.len(), files.join("\n"));
        if !against.is_empty() {
            text.push_str(&format!("\nTo look at:\n{}", clip(&against.join("\n"))));
        }
        Ok(ToolAnswer {
            text,
            files: Vec::new(),
            undo: Some(undo),
            ..ToolAnswer::default()
        })
    }
}

/// Terminal colors and the like, taken out of what a program wrote.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            if c != '\r' || chars.peek() != Some(&'\n') {
                out.push(c);
            }
            continue;
        }
        if chars.next_if_eq(&'[').is_some() {
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        }
    }
    out
}

/// How a run went, for the model: its end, its tests, then its output.
pub(crate) fn told_report(report: &Report) -> String {
    let mut text = match (&report.error, report.exit_code) {
        _ if report.running => format!(
            "\"{}\" still runs (run {}): get_run_output tells more, stop_run ends it.",
            report.name.trim(),
            report.id
        ),
        _ if report.stopped => "Stopped before it ended.".to_string(),
        (Some(error), _) => format!("Failed: {error}"),
        (None, Some(code)) => format!("Exit code {code}."),
        (None, None) => "Ended by a signal.".to_string(),
    };
    let tests: Vec<&Node> = report
        .tests
        .iter()
        .filter(|n| n.kind == Kind::Test)
        .collect();
    if !tests.is_empty() {
        let count = |status: Status| tests.iter().filter(|n| n.status == status).count();
        text.push_str(&format!(
            "\nTests: {} passed, {} failed, {} skipped, {} not finished.",
            count(Status::Passed),
            count(Status::Failed),
            count(Status::Skipped),
            count(Status::Aborted) + count(Status::Running)
        ));
    }
    // A suite that fails by itself (its setup, say) has a message of its own.
    let failed: Vec<&Node> = report
        .tests
        .iter()
        .filter(|n| n.status == Status::Failed && (n.kind == Kind::Test || n.message.is_some()))
        .collect();
    for node in failed.iter().take(FAILURES) {
        let suite = node
            .parent
            .as_ref()
            .and_then(|parent| report.tests.iter().find(|n| &n.id == parent))
            .map(|n| format!("{} > ", n.name))
            .unwrap_or_default();
        text.push_str(&format!("\nFailed: {suite}{}", node.name));
        if let Some(message) = &node.message {
            text.push_str(&format!("\n  {}", plain(message).trim()));
        }
        for line in node.trace.iter().flat_map(|t| t.lines()).take(TRACE_LINES) {
            text.push_str(&format!("\n  {}", line.trim_end()));
        }
    }
    if failed.len() > FAILURES {
        text.push_str(&format!("\n(and {} more failed)", failed.len() - FAILURES));
    }
    let output = plain(&report.output);
    if output.trim().is_empty() {
        text.push_str("\nNo output.");
    } else {
        text.push_str(&format!("\nOutput:\n{}", clip(output.trim_end())));
    }
    text
}

fn seconds(given: Option<u64>) -> Duration {
    Duration::from_secs(given.unwrap_or(RUN_DEFAULT_SECONDS).clamp(1, RUN_SECONDS))
}

fn seconds_schema() -> Value {
    json!({ "type": "integer", "minimum": 1, "maximum": RUN_SECONDS })
}

/// Builds or checks the project.
pub struct BuildProject(pub Arc<Code>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BuildInput {
    #[serde(default)]
    check: bool,
    #[serde(default)]
    timeout_seconds: Option<u64>,
}

impl AgentTool for BuildProject {
    fn spec(&self) -> ToolSpec {
        spec(
            "build_project",
            "Build the project with its own build tool, as the IDE's Build does, and get the \
             result and output. With check, run the project's code checks (linters) instead.",
            Risk::Execute,
            json!({
                "type": "object",
                "properties": {
                    "check": { "type": "boolean" },
                    "timeoutSeconds": seconds_schema()
                },
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let BuildInput {
            check,
            timeout_seconds,
        } = input(value)?;
        let start = if check { Start::Check } else { Start::Build };
        let report = (self.0.run)(cx.root, &start, seconds(timeout_seconds), cx.token)?;
        Ok(answer(told_report(&report), Vec::new()))
    }
}

/// Runs the tests of a file.
pub struct RunTests(pub Arc<Code>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TestsInput {
    path: String,
    #[serde(default)]
    test: Option<String>,
    #[serde(default)]
    timeout_seconds: Option<u64>,
}

impl AgentTool for RunTests {
    fn spec(&self) -> ToolSpec {
        spec(
            "run_tests",
            "Run the tests of a test file, or one of them (test: the name of its class, method \
             or function), as the IDE runs them, and get which passed, and why others failed. \
             Prefer it to running a test tool in the terminal.",
            Risk::Execute,
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "minLength": 1 },
                    "test": { "type": "string", "minLength": 1 },
                    "timeoutSeconds": seconds_schema()
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let TestsInput {
            path,
            test,
            timeout_seconds,
        } = input(value)?;
        let (file, relative) = resolve(cx, &path)?;
        let text = text_of(cx, &file, &relative)?;
        let line = match test {
            None => None,
            Some(test) => {
                // Named with its package or class too: `a.b.CTest`, `CTest#works`.
                let short = test.rsplit(['.', '#', ':']).next().unwrap_or(&test);
                let named = find_symbol(&text, &test, None);
                let at = named
                    .or_else(|| find_symbol(&text, short, None))
                    .ok_or_else(|| {
                        Error::new("ai.tool-symbol-not-found")
                            .with("symbol", test.as_str())
                            .with("path", relative.as_str())
                    })?;
                Some(text[..at].matches('\n').count())
            }
        };
        let start = Start::Tests {
            path: file,
            text,
            line,
        };
        let report = (self.0.run)(cx.root, &start, seconds(timeout_seconds), cx.token)?;
        Ok(answer(told_report(&report), Vec::new()))
    }
}

/// The project's run configurations.
pub struct ListRunConfigurations(pub Arc<Code>);

impl AgentTool for ListRunConfigurations {
    fn spec(&self) -> ToolSpec {
        spec(
            "list_run_configurations",
            "The run configurations of the project: how its programs and tests are started, by \
             name.",
            Risk::Read,
            json!({ "type": "object", "properties": {}, "additionalProperties": false }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, _value: &Value) -> Result<ToolAnswer> {
        let lines: Vec<String> = (self.0.configurations)(cx.root)
            .into_iter()
            .map(|(name, kind)| format!("{name} ({kind})"))
            .collect();
        let text = if lines.is_empty() {
            "(none)".to_string()
        } else {
            lines.join("\n")
        };
        Ok(answer(text, Vec::new()))
    }
}

/// The configuration of `known` that `name` means: by its name, or as it is listed
/// (`name (type)`).
pub(crate) fn configuration_named(known: &[(String, String)], name: &str) -> Option<String> {
    let exact = known.iter().find(|(known, _)| known == name);
    exact
        .or_else(|| {
            known
                .iter()
                .find(|(known, kind)| format!("{known} ({kind})") == name)
        })
        .map(|(known, _)| known.clone())
}

/// Runs a configuration.
pub struct RunConfiguration(pub Arc<Code>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunInput {
    name: String,
    #[serde(default)]
    timeout_seconds: Option<u64>,
}

impl AgentTool for RunConfiguration {
    fn spec(&self) -> ToolSpec {
        spec(
            "run_configuration",
            "Start a run configuration of the project by name and follow it for \
             timeoutSeconds. A program that runs on, such as a server, is left running in the \
             IDE's Run window: give a short time for one.",
            Risk::Execute,
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "minLength": 1 },
                    "timeoutSeconds": seconds_schema()
                },
                "required": ["name"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let RunInput {
            name,
            timeout_seconds,
        } = input(value)?;
        let known = (self.0.configurations)(cx.root);
        let start = Start::Configuration(configuration_named(&known, &name).unwrap_or(name));
        let report = (self.0.run)(cx.root, &start, seconds(timeout_seconds), cx.token)?;
        Ok(answer(told_report(&report), Vec::new()))
    }
}

#[derive(Deserialize)]
struct RunId {
    run: u64,
}

fn run_id_schema() -> Value {
    json!({
        "type": "object",
        "properties": { "run": { "type": "integer", "minimum": 0 } },
        "required": ["run"],
        "additionalProperties": false
    })
}

/// How a run started before stands.
pub struct GetRunOutput(pub Arc<Code>);

impl AgentTool for GetRunOutput {
    fn spec(&self) -> ToolSpec {
        spec(
            "get_run_output",
            "How a run that went on stands now, and its output.",
            Risk::Read,
            run_id_schema(),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let report = (self.0.report)(cx.root, input::<RunId>(value)?.run)?;
        Ok(answer(told_report(&report), Vec::new()))
    }
}

/// Ends a run.
pub struct StopRun(pub Arc<Code>);

impl AgentTool for StopRun {
    fn spec(&self) -> ToolSpec {
        spec(
            "stop_run",
            "End a run that went on.",
            Risk::Execute,
            run_id_schema(),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        (self.0.stop)(cx.root, input::<RunId>(value)?.run)?;
        Ok(answer("Stopped.".into(), Vec::new()))
    }
}

/// The problems the IDE finds in files.
pub struct GetDiagnostics(pub Arc<Code>, pub Arc<crate::ai_ide_tools::Ide>);

#[derive(Deserialize)]
struct DiagnosticsInput {
    #[serde(default)]
    path: Option<String>,
}

impl AgentTool for GetDiagnostics {
    fn spec(&self) -> ToolSpec {
        spec(
            "get_diagnostics",
            "The problems (errors, warnings) the IDE finds in a file, open or not, or in every \
             open file of the project when path is left out.",
            Risk::Read,
            json!({
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let DiagnosticsInput { path } = input(value)?;
        let Some(path) = path else {
            let text = crate::ai_ide_tools::open_problems(&self.1, cx.root, cx.ignore);
            return Ok(answer(text, Vec::new()));
        };
        let (file, relative) = resolve(cx, &path)?;
        if !file.is_file() {
            return Err(Error::new("ai.tool-not-found").with("path", relative));
        }
        let text = match (self.0.check)(cx.root, &file, true, cx.token)? {
            Some(problems) => told(problem_lines(&relative, problems)),
            None => format!("{relative}: the IDE has no language support that checks this file"),
        };
        Ok(answer(text, Vec::new()))
    }
}

/// The errors of `files`, a line each, as far as the IDE can tell; those that cannot be checked
/// are left out.
pub fn errors_in(code: &Code, cx: &ToolCx<'_>, files: &[PathBuf]) -> Vec<String> {
    let mut lines = Vec::new();
    for file in files {
        if cx.token.is_cancelled() {
            break;
        }
        let Ok((file, relative)) = resolve(cx, &file.to_string_lossy()) else {
            continue;
        };
        if !file.is_file() {
            continue;
        }
        match (code.check)(cx.root, &file, false, cx.token) {
            Ok(problems) => {
                let errors = problems
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|p| p.severity == "error")
                    .collect();
                lines.extend(problem_lines(&relative, errors));
            }
            Err(error) => {
                tracing::debug!(code = error.code(), %relative, "a changed file was not checked");
            }
        }
    }
    lines
}

/// The tools of this module.
pub fn tools(code: &Arc<Code>, ide: &Arc<crate::ai_ide_tools::Ide>) -> Vec<Arc<dyn AgentTool>> {
    vec![
        Arc::new(GetDiagnostics(Arc::clone(code), Arc::clone(ide))),
        Arc::new(FindUsages(Arc::clone(code))),
        Arc::new(FindDeclaration(Arc::clone(code))),
        Arc::new(ShowHierarchy(Arc::clone(code))),
        Arc::new(RefactorSymbol(Arc::clone(code))),
        Arc::new(BuildProject(Arc::clone(code))),
        Arc::new(RunTests(Arc::clone(code))),
        Arc::new(ListRunConfigurations(Arc::clone(code))),
        Arc::new(RunConfiguration(Arc::clone(code))),
        Arc::new(GetRunOutput(Arc::clone(code))),
        Arc::new(StopRun(Arc::clone(code))),
        // In place of the one that cannot leave a command running.
        Arc::new(crate::ai_ide_tools::TerminalCommand(Some(Arc::clone(code)))),
    ]
}

#[cfg(test)]
#[path = "ai_code_tools_test.rs"]
mod tests;
