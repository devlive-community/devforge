//! Commands of the user that run by themselves while the agent works (`ai.hooks`): after it
//! changed files, such as a formatter, and once it is done with a task that changed some, such
//! as the tests. What one that fails says goes to the agent, which can then put it right.
//!
//! Only the user's own settings name them: a project cannot have the IDE run something.

use std::path::Path;
use std::time::Duration;

use devforge_ai::{Ignore, Sandbox};
use devforge_base::CancellationToken;
use serde::Deserialize;
use serde_json::Value;

use crate::ai_ide_tools::{Ran, run_line};

/// The setting that lists them.
pub const SETTING: &str = "ai.hooks";
/// Stands for the files in a command, each quoted.
const FILES: &str = "{files}";
/// Said before what a failed one said. The page tells it from the user's words by its start
/// (`isNote` in frontend/app/src/ai/agentModel.ts).
pub const FAILED: &str = "A command the user has run after your work failed. Put right what your \
changes caused; if something else did, say so.";
const CHANGED_LIMIT: Duration = Duration::from_secs(60);
const DONE_LIMIT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum When {
    /// The agent changed files.
    Changed,
    /// It is done with a task.
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Hook {
    pub when: When,
    pub command: String,
    /// The files it is for, as ignore files name them (`*.rs`, `web/`), separated by spaces;
    /// all when empty.
    #[serde(default)]
    pub files: String,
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
    Some(format!("'./{}'", file.replace('\'', r"'\''")))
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
            When::Changed => CHANGED_LIMIT,
            When::Done => DONE_LIMIT,
        };
        match run_line(root, &self.line(files), Sandbox::Off, limit, token) {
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
}

#[cfg(test)]
#[path = "ai_hooks_test.rs"]
mod tests;
