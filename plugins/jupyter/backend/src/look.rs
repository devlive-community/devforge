//! Looking at a notebook's code without running it: a small program of the plugin's own, run by
//! the notebook's Python, that finds mistakes and where names are defined.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use devforge_base::{Error, Result, programs};
use serde_json::Value;

const PROGRAM: &str = include_str!("python/look.py");
/// How long an answer may take; the first look into a large library is slow.
const ANSWER: Duration = Duration::from_secs(20);

fn failed(reason: impl ToString) -> Error {
    Error::new("jupyter.look-failed").with("reason", reason.to_string())
}

/// The program, running.
#[derive(Debug)]
pub struct Look {
    child: Child,
    input: ChildStdin,
    answers: Receiver<String>,
}

/// Where the program runs: nothing a project or somebody else put there may be loaded.
fn folder() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

impl Look {
    /// Starts it with the interpreter `python`.
    pub fn start(python: &Path) -> Result<Self> {
        let mut command = Command::new(python);
        command
            .args(["-c", PROGRAM])
            .env("PYTHONIOENCODING", "utf-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(folder) = folder() {
            command.current_dir(folder);
        }
        programs::on_search_path(&mut command);
        programs::quiet(&mut command);
        let mut child = command.spawn().map_err(failed)?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(failed("pipe"));
        };
        let (tell, answers) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(|line| line.ok()) {
                if tell.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            input,
            answers,
        })
    }

    /// Its answer to `question`. After an error it is of no more use.
    pub fn ask(&mut self, question: &Value) -> Result<Value> {
        writeln!(self.input, "{question}").map_err(failed)?;
        let line = self.answers.recv_timeout(ANSWER).map_err(failed)?;
        let mut answer: Value = serde_json::from_str(&line).map_err(failed)?;
        match answer["error"].as_str() {
            Some(reason) => Err(failed(reason)),
            None => Ok(answer["ok"].take()),
        }
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
#[path = "look_test.rs"]
mod tests;
