//! A task that is done only once a command of the user's succeeds, such as the tests: each time
//! the agent would end, the command runs, and what it said when it failed has the agent go on.
//!
//! It ends without that when the command failed too often, or when the agent changed nothing
//! since it failed last: going on would only spend tokens.

use std::path::Path;
use std::time::Duration;

use devforge_ai::Confinement;
use devforge_base::CancellationToken;
use serde_json::{Value, json};

use crate::ai_ide_tools::run_line;

/// Said before what the command said. The page tells it from the user's words by its start
/// (`isNote` in frontend/app/src/ai/agentModel.ts).
pub const NOT_YET: &str = "The task is not done yet: the user wants this command to succeed first. \
Find out why it fails and put that right; do not change the command or what it checks to have it \
pass. If you cannot, say why.";
/// How often the command may fail before the task ends without it.
pub const ROUNDS: u32 = 10;
/// How often a task goes on when the agent only ran commands.
const COMMANDS_ONLY: u32 = 2;
const LIMIT: Duration = Duration::from_secs(1800);

#[derive(Debug, PartialEq, Eq)]
pub enum Judged {
    /// The task may end: the command succeeded, there is none, or it was given up.
    End,
    /// The agent goes on with this.
    GoOn(String),
}

#[derive(Debug, Default)]
pub struct Goal {
    command: String,
    failed: u32,
    /// Files changed, or commands ran, since the command ran last.
    changed: bool,
    /// How often going on for commands alone is left: they may put something right without
    /// changing a file, or just look at the same failure again.
    commands_left: u32,
    over: bool,
}

impl Goal {
    pub fn new(command: Option<&str>) -> Self {
        Self {
            command: command.unwrap_or_default().trim().to_string(),
            commands_left: COMMANDS_ONLY,
            ..Self::default()
        }
    }

    /// Takes note that the agent changed files.
    pub fn touch(&mut self) {
        self.changed = true;
    }

    /// Takes note that it ran a command.
    pub fn ran_command(&mut self) {
        if !self.changed && self.commands_left > 0 {
            self.commands_left -= 1;
            self.changed = true;
        }
    }

    /// Runs the command in the project at `root`, now that the agent would end. `tell` is given
    /// the steps that show how it goes.
    pub fn judge(
        &mut self,
        root: &Path,
        token: &CancellationToken,
        tell: &mut dyn FnMut(&Value),
    ) -> Judged {
        if self.command.is_empty() || self.over || token.is_cancelled() {
            return Judged::End;
        }
        let command = self.command.clone();
        let mut say = |state: &str, round: u32| {
            tell(&json!({
                "kind": "goal", "command": command, "state": state, "round": round, "rounds": ROUNDS,
            }));
        };
        if self.failed > 0 && !std::mem::take(&mut self.changed) {
            self.over = true;
            say("unchanged", self.failed);
            return Judged::End;
        }
        self.changed = false;
        say("running", self.failed + 1);
        let ran = run_line(root, &self.command, &Confinement::default(), LIMIT, token);
        if token.is_cancelled() {
            say("stopped", self.failed + 1);
            return Judged::End;
        }
        let said = match ran {
            Ok(ran) if ran.status.is_some_and(|status| status.success()) => {
                self.over = true;
                say("met", self.failed + 1);
                return Judged::End;
            }
            Ok(ran) => ran.told(LIMIT, token),
            Err(error) => error.to_string(),
        };
        self.failed += 1;
        if self.failed >= ROUNDS {
            self.over = true;
            say("given-up", self.failed);
            return Judged::End;
        }
        say("failed", self.failed);
        Judged::GoOn(format!("{NOT_YET}\n{}\n{said}", self.command))
    }
}

#[cfg(test)]
#[path = "ai_goal_test.rs"]
mod tests;
