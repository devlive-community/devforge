//! Tools a project brings, kept loaded: each is a script of this plugin that Node.js runs and
//! that is asked one thing after another, a line of JSON each. An answer is a line of [`MARK`]
//! and JSON, so that what the project's code prints is not taken for one.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use serde_json::Value;

/// What an answer of a script starts with.
const MARK: &str = "\u{1}devforge ";
/// How long an answer may take; the first one loads the tool.
const PATIENCE: Duration = Duration::from_secs(60);

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub script: &'static str,
    pub args: Vec<String>,
    /// Where it runs; one runs for each folder.
    pub folder: PathBuf,
    /// The file it reads as it loads: a change of it starts it anew.
    pub config: Option<PathBuf>,
}

/// Why there is no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    Slow,
    Failed(String),
}

fn failed(reason: impl ToString) -> Stop {
    Stop::Failed(reason.to_string())
}

#[derive(Debug)]
struct Worker {
    child: Child,
    input: ChildStdin,
    answers: Receiver<String>,
    program: Program,
    /// When the configuration was written, as it was loaded.
    written: Option<SystemTime>,
}

fn written(program: &Program) -> Option<SystemTime> {
    let config = program.config.as_deref()?;
    std::fs::metadata(config).ok()?.modified().ok()
}

impl Worker {
    fn start(node: &Path, program: &Program) -> Result<Self, Stop> {
        let mut command = Command::new(node);
        command
            .arg("-e")
            .arg(program.script)
            .args(&program.args)
            .current_dir(&program.folder)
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
            .name("tool-answers".into())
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
            program: program.clone(),
            written: written(program),
        })
    }

    fn fits(&mut self, program: &Program) -> bool {
        self.program == *program
            && self.written == written(program)
            && matches!(self.child.try_wait(), Ok(None))
    }

    fn ask(&mut self, question: &Value) -> Result<Value, Stop> {
        // Node.js takes these two for the end of a line as well.
        let question = question
            .to_string()
            .replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029");
        writeln!(self.input, "{question}").map_err(failed)?;
        self.input.flush().map_err(failed)?;
        let answer = self
            .answers
            .recv_timeout(PATIENCE)
            .map_err(|error| match error {
                RecvTimeoutError::Timeout => Stop::Slow,
                RecvTimeoutError::Disconnected => failed("it ended"),
            })?;
        let answer: Value = serde_json::from_str(&answer).map_err(failed)?;
        match answer["error"].as_str() {
            Some(reason) => Err(failed(reason.lines().next().unwrap_or_default())),
            None => Ok(answer),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The running scripts of one tool, by their folder.
#[derive(Debug, Default)]
pub struct Workers(Mutex<HashMap<PathBuf, Arc<Mutex<Option<Worker>>>>>);

impl Workers {
    /// Asks `program`, started first when it does not run as it is now.
    pub fn ask(&self, node: &Path, program: &Program, question: &Value) -> Result<Value, Stop> {
        let place = Arc::clone(lock(&self.0).entry(program.folder.clone()).or_default());
        let mut worker = lock(&place);
        if !worker.as_mut().is_some_and(|worker| worker.fits(program)) {
            // The old one ends before the new one starts.
            drop(worker.take());
            *worker = Some(Worker::start(node, program)?);
        }
        let answer = match worker.as_mut() {
            Some(worker) => worker.ask(question),
            None => Err(failed("it ended")),
        };
        if answer.is_err() {
            *worker = None;
        }
        answer
    }

    /// Ends all of them.
    pub fn stop(&self) {
        lock(&self.0).clear();
    }
}
