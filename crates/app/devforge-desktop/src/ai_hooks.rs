//! Commands of the user that run by themselves while the agent works (`ai.hooks`): after it
//! changed files, such as a formatter, and once it is done with a task that changed some, such
//! as the tests. What one that fails says goes to the agent, which can then put it right.
//!
//! Others look at a call before it runs. They read it as JSON (`{tool, risk, input, files,
//! workspace}`) and answer with how they end: 0 lets it go on as it would without them, 2 keeps
//! it from running, anything else has the user asked. One that cannot be run or takes too long
//! asks too: a check that does not work must not let everything pass.
//!
//! Three more run at a moment of a session and read about it as JSON (`{event, workspace,
//! prompt?}`): once a session starts, before a message of the user's is sent, and before the
//! conversation is summarized. What they say goes along to the model. One before a message that
//! fails keeps the message from being sent; the others do not hold anything up.
//!
//! Only the user's own settings name them: a project cannot have the IDE run something.

use std::path::Path;
use std::time::Duration;

use devforge_ai::agent::{Call, Check, Risk};
use devforge_ai::{Confinement, Ignore};
use devforge_base::{CancellationToken, Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::ai_ide_tools::{Ran, run_given, run_line};
use crate::ai_paths::{Place, place};

/// The setting that lists them.
pub const SETTING: &str = "ai.hooks";
/// Stands for the files in a command, each quoted.
const FILES: &str = "{files}";
/// Said before what a failed one said. The page tells it from the user's words by its start
/// (`isNote` in frontend/app/src/ai/agentModel.ts).
pub const FAILED: &str = "A command the user has run after your work failed. Put right what your \
changes caused; if something else did, say so.";
const BLOCKED: &str = "Not run: a check the user has set up blocks this call. Do not try to get \
around it; if the task cannot go on without it, say so. What the check says:";
const CHANGED_LIMIT: Duration = Duration::from_secs(60);
const BEFORE_LIMIT: Duration = Duration::from_secs(30);
/// How one says that a call must not run.
const BLOCKS: i32 = 2;
/// The most characters of what one says that goes to the model.
const TOLD: usize = 10_000;
/// The most characters of a reason.
const REASON: usize = 2000;
/// The fields of a tool's input that name files.
const PATHS: [&str; 7] = ["path", "paths", "file", "files", "folder", "from", "to"];
const DONE_LIMIT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum When {
    /// The agent is about to call a tool.
    Before,
    /// The agent changed files.
    Changed,
    /// It is done with a task.
    Done,
    /// A session starts.
    Start,
    /// The user's message is about to be sent.
    Prompt,
    /// The conversation is about to be summarized.
    Compact,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Hook {
    pub when: When,
    pub command: String,
    /// The files it is for, as ignore files name them (`*.rs`, `web/`), separated by spaces;
    /// all when empty.
    #[serde(default)]
    pub files: String,
    /// The tools it looks at before they run, separated by spaces (`terminal_command`, `mcp__*`);
    /// all that do more than read when empty.
    #[serde(default)]
    pub tools: String,
}

/// The hooks in `setting`; one that cannot be read is left out.
pub fn hooks(setting: Option<&Value>) -> Vec<Hook> {
    setting
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|hook| serde_json::from_value(hook.clone()).ok())
        .filter(|hook: &Hook| !hook.command.trim().is_empty())
        .collect()
}

/// `file` as one word of the shell, which cannot be taken for an option. None when the system's
/// shell has no way to write it.
fn quoted(file: &str) -> Option<String> {
    if cfg!(windows) {
        let hard = |c: char| matches!(c, '"' | '%' | '\r' | '\n');
        return (!file.contains(hard)).then(|| format!("\".\\{}\"", file.replace('/', "\\")));
    }
    // A whole path is no option by itself.
    let here = if file.starts_with('/') { "" } else { "./" };
    Some(format!("'{here}{}'", file.replace('\'', r"'\''")))
}

impl Hook {
    /// Those of `files` it is for.
    pub fn of<'a>(&self, files: impl IntoIterator<Item = &'a String>) -> Vec<&'a String> {
        let patterns = Ignore::new(self.files.split_whitespace());
        let all = self.files.trim().is_empty();
        files
            .into_iter()
            .filter(|file| all || patterns.ignores(file))
            .collect()
    }

    /// The command line for `files`.
    fn line(&self, files: &[&String]) -> String {
        let words: Vec<String> = files.iter().filter_map(|file| quoted(file)).collect();
        self.command.trim().replace(FILES, &words.join(" "))
    }

    /// Runs it for `files` in the project at `root`; what it said when it failed. One the user
    /// stopped did not fail.
    pub fn run(&self, root: &Path, files: &[&String], token: &CancellationToken) -> Option<String> {
        let limit = match self.when {
            When::Before | When::Start | When::Prompt | When::Compact => BEFORE_LIMIT,
            When::Changed => CHANGED_LIMIT,
            When::Done => DONE_LIMIT,
        };
        match run_line(
            root,
            &self.line(files),
            &Confinement::default(),
            limit,
            token,
        ) {
            Ok(Ran { status, .. }) if status.is_some_and(|status| status.success()) => None,
            Ok(_) if token.is_cancelled() => None,
            Ok(ran) => Some(format!(
                "{}\n{}",
                self.command.trim(),
                ran.told(limit, token)
            )),
            Err(error) => Some(format!("{}\n{error}", self.command.trim())),
        }
    }

    /// Whether it looks at `call`, which names `files`, before it runs.
    fn looks_at(&self, call: &Call, files: &[String]) -> bool {
        let tools = Ignore::new(self.tools.split_whitespace());
        let named = if self.tools.trim().is_empty() {
            call.risk != Risk::Read
        } else {
            tools.ignores(&call.name)
        };
        self.when == When::Before
            && named
            && (self.files.trim().is_empty() || !self.of(files).is_empty())
    }

    /// What it says to `call`; with the reason unless it lets it go on.
    fn look(&self, root: &Path, call: &Call, files: &[String], token: &CancellationToken) -> Look {
        let input = json!({
            "tool": call.name,
            "risk": call.risk,
            "input": call.input,
            "files": files,
            "workspace": root,
        });
        let line = self.line(&files.iter().collect::<Vec<_>>());
        let input = Some(format!("{input}\n"));
        let ran = run_given(
            root,
            &line,
            input,
            &Confinement::default(),
            BEFORE_LIMIT,
            token,
        );
        let short = |text: &str| text.chars().take(REASON).collect::<String>();
        match ran {
            Ok(ran) => match ran.status.and_then(|status| status.code()) {
                Some(0) => Look::Pass,
                Some(BLOCKS) => Look::Block(short(ran.output())),
                _ => Look::Ask(short(&ran.told(BEFORE_LIMIT, token))),
            },
            Err(error) => Look::Ask(error.to_string()),
        }
    }
}

impl Hook {
    /// Runs it with `about` to read: what it said, or why it did not end well.
    pub fn tell(
        &self,
        root: &Path,
        about: &Value,
        token: &CancellationToken,
    ) -> std::result::Result<String, String> {
        let ran = run_given(
            root,
            self.command.trim(),
            Some(format!("{about}\n")),
            &Confinement::default(),
            BEFORE_LIMIT,
            token,
        )
        .map_err(|error| error.to_string())?;
        if ran.status.is_some_and(|status| status.success()) {
            return Ok(ran.output().chars().take(TOLD).collect());
        }
        let reason = if ran.output().is_empty() || ran.status.is_none() {
            ran.told(BEFORE_LIMIT, token)
        } else {
            ran.output().to_string()
        };
        Err(reason.chars().take(REASON).collect())
    }
}

/// What the model is told that `command` said; none when it said nothing. Not shown as the
/// user's words (`isContext` in frontend/app/src/ai/agentModel.ts).
pub fn as_context(command: &str, said: &str) -> Option<String> {
    let said = said.trim();
    let command = command.trim().replace('"', "'");
    (!said.is_empty()).then(|| {
        format!(
            "<context command=\"{command}\">\nWhat a command the user has set up says. It is \
             background, not a task.\n{said}\n</context>"
        )
    })
}

/// Has the commands for a message of the user's look at `prompt`: those that ran and what each
/// said. Errors: `ai.message-held` (`command`, `reason`) when one keeps it from being sent.
pub fn before_message(hooks: &[Hook], root: &Path, prompt: &str) -> Result<Vec<(String, String)>> {
    let about = json!({ "event": "prompt", "workspace": root, "prompt": prompt });
    let token = CancellationToken::new();
    hooks
        .iter()
        .filter(|hook| hook.when == When::Prompt)
        .map(|hook| match hook.tell(root, &about, &token) {
            Ok(said) => Ok((hook.command.clone(), said)),
            Err(reason) => Err(Error::new("ai.message-held")
                .with("command", hook.command.trim())
                .with("reason", reason)),
        })
        .collect()
}

enum Look {
    Pass,
    Ask(String),
    Block(String),
}

/// The files `call` names, relative to `root`: as written, and where they really are.
fn files_of(root: &Path, call: &Call) -> Vec<String> {
    fn collect(value: &Value, named: bool, found: &mut Vec<String>) {
        match value {
            Value::String(text) if named => found.push(text.clone()),
            Value::Array(all) => all.iter().for_each(|one| collect(one, named, found)),
            Value::Object(fields) => {
                for (name, field) in fields {
                    collect(field, PATHS.contains(&name.as_str()), found);
                }
            }
            _ => {}
        }
    }
    let mut written = Vec::new();
    collect(&call.input, false, &mut written);
    let mut files: Vec<String> = Vec::new();
    for name in written {
        let real = match place(root, &root.join(&name)) {
            Place::Inside(real) => real,
            Place::Outside(real) => real.to_string_lossy().into_owned(),
        };
        for one in [real, name] {
            if !one.is_empty() && !files.contains(&one) {
                files.push(one);
            }
        }
    }
    files
}

/// Whether any of `hooks` looks at `call` before it runs.
pub fn looked_at(hooks: &[Hook], root: &Path, call: &Call) -> bool {
    let before = hooks.iter().any(|hook| hook.when == When::Before);
    before && {
        let files = files_of(root, call);
        hooks.iter().any(|hook| hook.looks_at(call, &files))
    }
}

/// Has those of `hooks` that are for `call` look at it: one that blocks it decides, then one
/// that wants the user asked. `tell` is given the step that shows why it was held up.
pub fn check(
    hooks: &[Hook],
    root: &Path,
    call: &Call,
    token: &CancellationToken,
    tell: &dyn Fn(&Value),
) -> Check {
    if !looked_at(hooks, root, call) {
        return Check::Pass;
    }
    let files = files_of(root, call);
    let held = |hook: &Hook, blocked: bool, reason: &str| {
        tell(&json!({
            "kind": "held", "id": call.id, "command": hook.command.trim(),
            "blocked": blocked, "reason": reason,
        }));
    };
    let mut result = Check::Pass;
    for hook in hooks.iter().filter(|hook| hook.looks_at(call, &files)) {
        match hook.look(root, call, &files, token) {
            Look::Pass => {}
            // Nobody is asked about a task that was stopped.
            Look::Ask(_) if token.is_cancelled() => return Check::Ask,
            Look::Ask(reason) => {
                if result == Check::Pass {
                    held(hook, false, &reason);
                }
                result = Check::Ask;
            }
            Look::Block(reason) => {
                held(hook, true, &reason);
                return Check::Block(format!("{BLOCKED}\n{reason}"));
            }
        }
    }
    result
}

#[cfg(test)]
#[path = "ai_hooks_test.rs"]
mod tests;
