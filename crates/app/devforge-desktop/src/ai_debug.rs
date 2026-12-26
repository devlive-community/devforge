//! The agent's tools for debugging: breakpoints, a program run up to them, steps, and what
//! holds in a program that stopped. They use the sessions of the IDE's debugger, so the user
//! sees all of it in the Debug window and can go on by hand.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use devforge_ai::{Risk, ToolDef, ToolSpec};
use devforge_base::{CancellationToken, Error, Result};
use devforge_dap_bridge::{Frame, Session, State, Step, Variable};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx, resolve};
use crate::debugger::{Debugger, UserBreakpoint};
use crate::executions::Executions;
use crate::projects::Shell;
use crate::sessions::Windows;

const TICK: Duration = Duration::from_millis(50);
/// How long a program is followed when the model says nothing, and at most.
const SECONDS: u64 = 60;
const MOST_SECONDS: u64 = 600;
const FRAMES: u32 = 15;
/// How many variables of one place are told, and how much of a value.
const VARIABLES: usize = 50;
const VALUE: usize = 300;
/// How much of the end of a program's output is told.
const OUTPUT: usize = 4_000;

/// What the tools use of the IDE, none of it kept alive by them.
#[derive(Clone)]
pub struct Debugging {
    pub executions: Weak<Executions>,
    pub debugger: Weak<Debugger>,
    pub windows: Weak<Windows>,
    pub shell: Arc<dyn Shell>,
}

impl std::fmt::Debug for Debugging {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Debugging").finish_non_exhaustive()
    }
}

struct Reach {
    executions: Arc<Executions>,
    debugger: Arc<Debugger>,
    windows: Arc<Windows>,
    /// The window of the project.
    window: String,
}

fn input<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T> {
    serde_json::from_value(value.clone()).map_err(|e| invalid(e.to_string()))
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::new("ai.tool-input-invalid").with("reason", reason.into())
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

fn answer(text: String) -> ToolAnswer {
    ToolAnswer {
        text,
        files: Vec::new(),
        undo: None,
        ..ToolAnswer::default()
    }
}

fn clipped(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

impl Debugging {
    fn reach(&self, root: &Path) -> Result<Reach> {
        let gone = || Error::new("ai.tool-unavailable");
        let windows = self.windows.upgrade().ok_or_else(gone)?;
        let window = windows
            .labels()
            .into_iter()
            .find(|label| self.shell.project_of(label).as_deref() == Some(root))
            .ok_or_else(|| Error::new("ai.tool-no-window"))?;
        Ok(Reach {
            executions: self.executions.upgrade().ok_or_else(gone)?,
            debugger: self.debugger.upgrade().ok_or_else(gone)?,
            windows,
            window,
        })
    }
}

fn told_variable(variable: &Variable) -> String {
    let kind = variable
        .kind
        .as_deref()
        .map(|kind| format!(": {kind}"))
        .unwrap_or_default();
    let more = if variable.reference == 0 {
        ""
    } else {
        " {…}"
    };
    let value = clipped(&variable.value, VALUE).replace('\n', "\\n");
    format!("  {}{kind} = {value}{more}", variable.name)
}

fn told_variables(variables: &[Variable]) -> String {
    let mut lines: Vec<String> = variables
        .iter()
        .take(VARIABLES)
        .map(told_variable)
        .collect();
    if variables.len() > VARIABLES {
        lines.push(format!("  ({} more)", variables.len() - VARIABLES));
    }
    if lines.is_empty() {
        lines.push("  (none)".into());
    }
    lines.join("\n")
}

fn told_frame(root: &Path, frame: &Frame) -> String {
    let place = match (&frame.path, &frame.source) {
        (Some(path), _) => {
            let path = path.strip_prefix(root).unwrap_or(path);
            format!(" {}:{}", path.display(), frame.line)
        }
        (None, Some(source)) => format!(" ({source}:{})", frame.line),
        (None, None) => String::new(),
    };
    format!("{}{place}", frame.name)
}

/// The frames, a line each. Those of libraries below the first are only counted.
fn told_stack(root: &Path, frames: &[Frame]) -> String {
    let mut text = String::new();
    let mut left_out = 0;
    let count = |text: &mut String, left_out: &mut usize| {
        if *left_out > 0 {
            text.push_str(&format!("\n  ({left_out} of libraries)"));
            *left_out = 0;
        }
    };
    for (at, frame) in frames.iter().enumerate() {
        let library = frame.path.as_ref().is_none_or(|p| !p.starts_with(root))
            || frame.hint.as_deref() == Some("subtle");
        if at > 0 && library {
            left_out += 1;
            continue;
        }
        count(&mut text, &mut left_out);
        text.push_str(&format!("\n  #{at} {}", told_frame(root, frame)));
    }
    count(&mut text, &mut left_out);
    text
}

impl Reach {
    /// How execution `id` of the project stands. Errors: `run.execution.unknown`.
    fn summary(&self, id: u64) -> Result<Value> {
        self.executions
            .list(&self.window)
            .into_iter()
            .find(|e| e["id"].as_u64() == Some(id))
            .ok_or_else(|| Error::new("run.execution.unknown").with("execution", id))
    }

    fn over(&self, id: u64) -> bool {
        self.summary(id).map_or(true, |s| {
            matches!(s["state"].as_str(), Some("exited" | "failed"))
        })
    }

    /// The session of `id`, stopped. Errors: `ai.tool-not-stopped`, `run.execution.unknown`,
    /// `debug.session.unknown`.
    fn stopped(&self, id: u64) -> Result<Arc<Session>> {
        self.summary(id)?;
        let session = self.debugger.session(id)?;
        if session.state() == State::Stopped {
            Ok(session)
        } else {
            Err(Error::new("ai.tool-not-stopped"))
        }
    }

    /// The thread that stopped.
    fn thread(session: &Session) -> Result<i64> {
        if let Some(thread) = session.stopped().and_then(|stopped| stopped.thread) {
            return Ok(thread);
        }
        let threads = session.threads()?;
        threads
            .first()
            .map(|thread| thread.id)
            .ok_or_else(|| Error::new("ai.tool-not-stopped"))
    }

    /// Follows run `id` until it stops somewhere, ends or `limit` is over, and tells how it
    /// stands then.
    fn follow(
        &self,
        root: &Path,
        id: u64,
        limit: Duration,
        token: &CancellationToken,
    ) -> Result<String> {
        let until = Instant::now() + limit;
        loop {
            if self
                .debugger
                .session(id)
                .is_ok_and(|session| session.state() == State::Stopped)
            {
                return self.state(root, id, 0);
            }
            if self.over(id) {
                return self.ended(id);
            }
            if token.is_cancelled() {
                return Err(Error::cancelled());
            }
            if Instant::now() >= until {
                let mut text = format!(
                    "Run {id} runs on: it stopped nowhere within {} seconds.",
                    limit.as_secs()
                );
                for (path, line, why) in self.unset(id) {
                    let path = path
                        .strip_prefix(root)
                        .unwrap_or(&path)
                        .display()
                        .to_string();
                    text.push_str(&format!(
                        "\nThe breakpoint at {path}:{line} is not set{why}."
                    ));
                }
                return Ok(text);
            }
            std::thread::sleep(TICK);
        }
    }

    /// The breakpoints the program did not take, and why as far as is known.
    fn unset(&self, id: u64) -> Vec<(PathBuf, u32, String)> {
        let Ok(session) = self.debugger.session(id) else {
            return Vec::new();
        };
        let mut unset = Vec::new();
        for (path, states) in session.breakpoints() {
            for state in states.iter().filter(|state| !state.verified) {
                let why = state.message.as_ref().map(|m| format!(" ({m})"));
                unset.push((path.clone(), state.line, why.unwrap_or_default()));
            }
        }
        unset
    }

    fn ended(&self, id: u64) -> Result<String> {
        let summary = self.summary(id)?;
        let error: Option<Error> = serde_json::from_value(summary["error"].clone()).ok();
        let mut text = match (error, summary["exitCode"].as_i64()) {
            (Some(error), _) => format!("Run {id} failed: {error}"),
            (None, Some(code)) => format!("Run {id} ended with exit code {code}."),
            (None, None) => format!("Run {id} ended."),
        };
        let output: String = self.executions.output(id)?["chunks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|chunk| chunk["text"].as_str())
            .collect();
        let from = output.chars().count().saturating_sub(OUTPUT);
        let end: String = output.chars().skip(from).collect();
        if !end.trim().is_empty() {
            let part = if from > 0 {
                "The end of its output"
            } else {
                "Output"
            };
            text.push_str(&format!(" {part}:\n{end}"));
        }
        Ok(text)
    }

    /// Where run `id` stopped, its stack, and the variables of frame `index` of that.
    fn state(&self, root: &Path, id: u64, index: usize) -> Result<String> {
        let session = self.stopped(id)?;
        let thread = Self::thread(&session)?;
        let frames = self.debugger.stack(id, thread, FRAMES)?;
        let reason = session
            .stopped()
            .map(|stopped| stopped.reason)
            .unwrap_or_default();
        let mut text = format!("Run {id} stopped ({reason}).");
        if reason == "exception"
            && let Ok(Some(exception)) = session.exception(thread)
        {
            let said = exception.description.unwrap_or_default();
            text.push_str(&format!("\nException: {} {said}", exception.id));
        }
        text.push_str("\nStack:");
        text.push_str(&told_stack(root, &frames));
        if let Some(frame) = frames.get(index) {
            let variables = variables_of(&session, frame)?;
            text.push_str(&format!(
                "\nVariables of #{index}:\n{}",
                told_variables(&variables)
            ));
        }
        Ok(text)
    }

    /// Frame `index` of the thread that stopped.
    fn frame(&self, id: u64, session: &Session, index: usize) -> Result<Frame> {
        let thread = Self::thread(session)?;
        let frames = self.debugger.stack(id, thread, FRAMES)?;
        frames
            .into_iter()
            .nth(index)
            .ok_or_else(|| invalid(format!("there is no frame {index}")))
    }
}

/// The variables of `frame`, without those that are costly to ask for, such as globals.
fn variables_of(session: &Session, frame: &Frame) -> Result<Vec<Variable>> {
    let mut variables = Vec::new();
    for scope in session.scopes(frame.id)? {
        if !scope.expensive {
            variables.extend(session.variables(scope.reference)?);
        }
    }
    Ok(variables)
}

fn seconds(asked: Option<u64>) -> Duration {
    Duration::from_secs(asked.unwrap_or(SECONDS).clamp(1, MOST_SECONDS))
}

fn seconds_schema() -> Value {
    json!({ "type": "integer", "minimum": 1, "maximum": MOST_SECONDS })
}

/// Adds breakpoints to a file, and takes some away.
#[derive(Debug)]
pub struct SetBreakpoints(pub Debugging);

#[derive(Deserialize)]
struct BreakpointsInput {
    path: String,
    #[serde(default)]
    add: Vec<UserBreakpoint>,
    #[serde(default)]
    remove: Vec<u32>,
}

impl AgentTool for SetBreakpoints {
    fn spec(&self) -> ToolSpec {
        spec(
            "set_breakpoints",
            "Add breakpoints to a file, and remove some. Lines are counted from 1. With \
             condition, an expression in the program's language, it stops only where that is \
             true; with logMessage it does not stop but prints that, {expressions} in braces \
             filled in. They are the user's breakpoints too: leave those you did not add, and \
             remove yours when you are done.",
            Risk::Execute,
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "minLength": 1 },
                    "add": { "type": "array", "items": {
                        "type": "object",
                        "properties": {
                            "line": { "type": "integer", "minimum": 1 },
                            "condition": { "type": "string" },
                            "logMessage": { "type": "string" }
                        },
                        "required": ["line"],
                        "additionalProperties": false
                    } },
                    "remove": { "type": "array", "items": { "type": "integer", "minimum": 1 } }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let BreakpointsInput { path, add, remove } = input(value)?;
        let (file, relative) = resolve(cx, &path)?;
        if !file.is_file() {
            return Err(Error::new("ai.tool-not-found").with("path", relative));
        }
        let reach = self.0.reach(cx.root)?;
        let key = file.display().to_string();
        let mut list = reach
            .debugger
            .breakpoints(cx.root)?
            .remove(&key)
            .unwrap_or_default();
        list.retain(|b| !remove.contains(&b.line) && !add.iter().any(|a| a.line == b.line));
        list.extend(add);
        reach.debugger.set_breakpoints(cx.root, &key, &list)?;
        reach.windows.notify(
            &reach.window,
            crate::debugger::BREAKPOINTS,
            json!({ "path": key }),
        );
        let mut lines: Vec<u32> = list.iter().map(|b| b.line).collect();
        lines.sort_unstable();
        let lines: Vec<String> = lines.iter().map(u32::to_string).collect();
        Ok(answer(if lines.is_empty() {
            format!("{relative} has no breakpoints.")
        } else {
            format!("Breakpoints of {relative}: {}", lines.join(", "))
        }))
    }
}

/// Debugs a program until it stops.
#[derive(Debug)]
pub struct DebugProgram(pub Debugging);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DebugInput {
    #[serde(default)]
    configuration: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    line: Option<usize>,
    #[serde(default)]
    timeout_seconds: Option<u64>,
}

impl AgentTool for DebugProgram {
    fn spec(&self) -> ToolSpec {
        spec(
            "debug_program",
            "Run a program or test under the IDE's debugger until it stops at a breakpoint or \
             an exception, and get where that is, the stack and the variables. Set breakpoints \
             first. Name a run configuration, or the path of a file with something to run (a \
             main function, tests) and a line of the one to run, counted from 1; without a line \
             the first one is run. Then use debug_step, debug_state and debug_evaluate with the number of \
             the run, and stop_run when you are done. Worth it when reading the code does not \
             tell why it goes wrong.",
            Risk::Execute,
            json!({
                "type": "object",
                "properties": {
                    "configuration": { "type": "string", "minLength": 1 },
                    "path": { "type": "string", "minLength": 1 },
                    "line": { "type": "integer", "minimum": 1 },
                    "timeoutSeconds": seconds_schema()
                },
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let asked: DebugInput = input(value)?;
        let reach = self.0.reach(cx.root)?;
        // Models fill in both: the configuration is taken when there is one of that name.
        let name = asked.configuration.as_deref();
        let configuration = name.and_then(|name| {
            let listing = reach.executions.listing(cx.root);
            let all = listing.configurations.into_iter().chain(listing.temporary);
            let known: Vec<_> = all.map(|c| (c.name, c.kind)).collect();
            crate::ai_code_tools::configuration_named(&known, name)
        });
        let summary = match (configuration.as_deref(), name, &asked.path) {
            (Some(name), _, _) | (None, Some(name), None) => {
                reach.executions.start(&reach.window, name, true, &[])?
            }
            (None, _, Some(path)) => {
                let (file, relative) = resolve(cx, path)?;
                let text = (cx.open_text)(&file)
                    .or_else(|| std::fs::read_to_string(&file).ok())
                    .ok_or_else(|| {
                        Error::new("ai.tool-not-found").with("path", relative.as_str())
                    })?;
                let place = reach
                    .executions
                    .places(&reach.window, &file, &text)?
                    .into_iter()
                    .filter(|p| p.debuggable);
                // The line may be one inside the test or function.
                let place = match asked.line {
                    None => place.min_by_key(|p| p.line),
                    Some(line) => place.filter(|p| p.line < line).max_by_key(|p| p.line),
                }
                .ok_or_else(|| Error::new("ai.tool-nothing-to-debug").with("path", relative))?;
                let kind = Some(place.kind.as_str());
                reach
                    .executions
                    .start_here(&reach.window, &file, &text, place.line, kind, true)?["execution"]
                    .clone()
            }
            (None, None, None) => return Err(invalid("give a configuration or a path")),
        };
        let id = summary["id"].as_u64().unwrap_or_default();
        let followed = reach.follow(cx.root, id, seconds(asked.timeout_seconds), cx.token);
        if cx.token.is_cancelled() {
            reach.executions.stop(id)?;
        }
        Ok(answer(followed?))
    }
}

/// Lets a program that stopped go on.
#[derive(Debug)]
pub struct DebugStep(pub Debugging);

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Going {
    Over,
    Into,
    Out,
    Resume,
    Pause,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StepInput {
    run: u64,
    action: Going,
    #[serde(default)]
    timeout_seconds: Option<u64>,
}

impl AgentTool for DebugStep {
    fn spec(&self) -> ToolSpec {
        spec(
            "debug_step",
            "Let a program that stopped in the debugger go on: over the line, into the function \
             called there, out of the current function, or resume until it stops again. pause \
             stops one that runs. You get where it stops then.",
            Risk::Execute,
            json!({
                "type": "object",
                "properties": {
                    "run": { "type": "integer", "minimum": 0 },
                    "action": {
                        "type": "string",
                        "enum": ["over", "into", "out", "resume", "pause"]
                    },
                    "timeoutSeconds": seconds_schema()
                },
                "required": ["run", "action"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let StepInput {
            run,
            action,
            timeout_seconds,
        } = input(value)?;
        let reach = self.0.reach(cx.root)?;
        if let Going::Pause = action {
            reach.summary(run)?;
            let session = reach.debugger.session(run)?;
            if session.state() != State::Stopped {
                session.pause(Reach::thread(&session)?)?;
            }
        } else {
            let session = reach.stopped(run)?;
            let thread = Reach::thread(&session)?;
            match action {
                Going::Over => session.step(thread, Step::Over)?,
                Going::Into => session.step(thread, Step::Into)?,
                Going::Out => session.step(thread, Step::Out)?,
                Going::Resume | Going::Pause => session.resume(thread)?,
            }
        }
        let limit = seconds(timeout_seconds);
        Ok(answer(reach.follow(cx.root, run, limit, cx.token)?))
    }
}

/// What holds where a program stopped.
#[derive(Debug)]
pub struct DebugState(pub Debugging);

#[derive(Deserialize)]
struct StateInput {
    run: u64,
    #[serde(default)]
    frame: usize,
    #[serde(default)]
    variable: Vec<String>,
}

impl AgentTool for DebugState {
    fn spec(&self) -> ToolSpec {
        spec(
            "debug_state",
            "Where a program stopped in the debugger: the stack, and the variables of a frame \
             of it (0, the default, is the top one). For what is in a variable shown with {…}, \
             name the way to it in variable, such as [\"order\", \"items\", \"[0]\"].",
            Risk::Read,
            json!({
                "type": "object",
                "properties": {
                    "run": { "type": "integer", "minimum": 0 },
                    "frame": { "type": "integer", "minimum": 0 },
                    "variable": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["run"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let StateInput {
            run,
            frame,
            variable,
        } = input(value)?;
        let reach = self.0.reach(cx.root)?;
        if variable.is_empty() {
            return Ok(answer(reach.state(cx.root, run, frame)?));
        }
        let session = reach.stopped(run)?;
        let mut among = variables_of(&session, &reach.frame(run, &session, frame)?)?;
        let mut told = String::new();
        for name in &variable {
            let found = among
                .iter()
                .find(|v| v.name == *name)
                .ok_or_else(|| invalid(format!("there is no {name}")))?;
            told = told_variable(found);
            among = match found.reference {
                0 => Vec::new(),
                reference => session.variables(reference)?,
            };
        }
        Ok(answer(format!(
            "{}\nIn it:\n{}",
            told.trim_start(),
            told_variables(&among)
        )))
    }
}

/// Has a program that stopped evaluate an expression.
#[derive(Debug)]
pub struct DebugEvaluate(pub Debugging);

#[derive(Deserialize)]
struct EvaluateInput {
    run: u64,
    expression: String,
    #[serde(default)]
    frame: usize,
}

impl AgentTool for DebugEvaluate {
    fn spec(&self) -> ToolSpec {
        spec(
            "debug_evaluate",
            "Evaluate an expression in the language of a program that stopped in the debugger, \
             in a frame of its stack (0, the default, is the top one). It runs in the program \
             and can change it: for what is in a variable use debug_state.",
            Risk::Execute,
            json!({
                "type": "object",
                "properties": {
                    "run": { "type": "integer", "minimum": 0 },
                    "expression": { "type": "string", "minLength": 1 },
                    "frame": { "type": "integer", "minimum": 0 }
                },
                "required": ["run", "expression"],
                "additionalProperties": false
            }),
        )
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let EvaluateInput {
            run,
            expression,
            frame,
        } = input(value)?;
        let reach = self.0.reach(cx.root)?;
        let session = reach.stopped(run)?;
        let frame = reach.frame(run, &session, frame)?;
        let result = session.evaluate(&expression, Some(frame.id), "repl")?;
        let mut text = told_variable(&result).trim_start().to_string();
        if result.reference != 0 {
            let inside = session.variables(result.reference)?;
            text.push_str(&format!("\nIn it:\n{}", told_variables(&inside)));
        }
        Ok(answer(text))
    }
}

/// The tools of this module.
pub fn tools(debugging: &Debugging) -> Vec<Arc<dyn AgentTool>> {
    vec![
        Arc::new(SetBreakpoints(debugging.clone())),
        Arc::new(DebugProgram(debugging.clone())),
        Arc::new(DebugStep(debugging.clone())),
        Arc::new(DebugState(debugging.clone())),
        Arc::new(DebugEvaluate(debugging.clone())),
    ]
}

#[cfg(test)]
#[path = "ai_debug_test.rs"]
mod tests;
