//! What language servers are busy with, as they report it with `$/progress`: importing a build,
//! indexing. What lasts longer than a moment is a background task of its project, with the
//! server's messages as its log, so nobody waits without knowing for what. An error the server
//! tells meanwhile makes the task fail.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use devforge_base::{Error, PluginId, Result};
use devforge_tasks::{LogLevel, TaskContext, TaskSpec};
use serde_json::{Value, json};

use crate::sessions::lock;
use crate::tasks::Tasks;

/// Work shorter than this is not shown.
const MOMENT: Duration = Duration::from_millis(1500);
/// Messages kept from before a work began: servers say what they are about to do.
const EARLIER: usize = 20;

/// A server: its project folder, plugin and id.
type Key = (PathBuf, PluginId, String);
/// Told when what a server is busy with changes.
type Changed = Arc<dyn Fn(&Key) + Send + Sync>;

#[derive(Debug)]
enum Said {
    Progress(Option<f32>),
    Line(LogLevel, String),
    End,
}

#[derive(Default)]
struct Busy {
    earlier: VecDeque<(LogLevel, String)>,
    /// By the server's token, the oldest first.
    works: Vec<(String, Sender<Said>)>,
    shown: HashSet<String>,
    /// What failed the last time it was done, by the server's title for it.
    failed: HashSet<String>,
}

/// One work: of which server, its token and title, and what users call the server.
#[derive(Clone)]
struct Work {
    key: Key,
    token: String,
    title: String,
    name: String,
}

#[derive(Default)]
pub struct ServerWorks {
    tasks: OnceLock<Weak<Tasks>>,
    changed: OnceLock<Changed>,
    busy: Mutex<HashMap<Key, Busy>>,
}

/// The LSP message type `kind` as a level.
fn level(kind: Option<i64>) -> LogLevel {
    match kind {
        Some(1) => LogLevel::Error,
        Some(2) => LogLevel::Warn,
        _ => LogLevel::Info,
    }
}

impl ServerWorks {
    pub fn set_tasks(&self, tasks: Weak<Tasks>) {
        let _ = self.tasks.set(tasks);
    }

    pub fn set_changed(&self, changed: impl Fn(&Key) + Send + Sync + 'static) {
        let _ = self.changed.set(Arc::new(changed));
    }

    /// Whether the server `key` works on something the user sees as a task.
    pub fn busy(&self, key: &Key) -> bool {
        lock(&self.busy)
            .get(key)
            .is_some_and(|busy| !busy.shown.is_empty())
    }

    /// Whether something the server `key` worked on failed and was not done since.
    pub fn failed(&self, key: &Key) -> bool {
        lock(&self.busy)
            .get(key)
            .is_some_and(|busy| !busy.failed.is_empty())
    }

    /// `$/progress` of the server `key`, which users know as `name`.
    pub fn progress(self: &Arc<Self>, key: &Key, name: &str, params: &Value) {
        let token = params["token"].to_string();
        let value = &params["value"];
        let fraction = value["percentage"]
            .as_f64()
            .map(|percent| (percent / 100.0).clamp(0.0, 1.0) as f32);
        let mut all = lock(&self.busy);
        let busy = all.entry(key.clone()).or_default();
        let at = busy.works.iter().position(|(own, _)| *own == token);
        match (value["kind"].as_str(), at) {
            (Some("begin"), None) => {
                let (say, said) = channel();
                for (level, text) in busy.earlier.drain(..) {
                    let _ = say.send(Said::Line(level, text));
                }
                let lines = [&value["title"], &value["message"]];
                for text in lines.into_iter().filter_map(Value::as_str) {
                    let _ = say.send(Said::Line(LogLevel::Info, text.to_string()));
                }
                busy.works.push((token.clone(), say));
                drop(all);
                let work = Work {
                    key: key.clone(),
                    token,
                    title: value["title"].as_str().unwrap_or_default().to_string(),
                    name: name.to_string(),
                };
                self.watch(work, said);
            }
            (Some("report"), Some(at)) => {
                let say = &busy.works[at].1;
                let _ = say.send(Said::Progress(fraction));
                // A message that only repeats the percentage says nothing new.
                let text = value["message"].as_str().unwrap_or_default();
                if text.chars().any(char::is_alphabetic) {
                    let _ = say.send(Said::Line(LogLevel::Info, text.to_string()));
                }
            }
            (Some("end"), Some(at)) => {
                let _ = busy.works.remove(at).1.send(Said::End);
            }
            _ => {}
        }
    }

    /// A message (`{type, message}`) of the server `key`: of its oldest work, else of the next.
    pub fn message(&self, key: &Key, params: &Value) {
        let text = params["message"].as_str().unwrap_or_default().trim_end();
        if text.is_empty() {
            return;
        }
        let line = (level(params["type"].as_i64()), text.to_string());
        let mut all = lock(&self.busy);
        let busy = all.entry(key.clone()).or_default();
        if let Some((_, say)) = busy.works.first() {
            let _ = say.send(Said::Line(line.0, line.1));
            return;
        }
        if busy.earlier.len() == EARLIER {
            busy.earlier.pop_front();
        }
        busy.earlier.push_back(line);
    }

    /// The server `key` ended: so did what it worked on.
    pub fn gone(&self, key: &Key) {
        lock(&self.busy).remove(key);
    }

    /// Shows a work as a task once it lasts, or when it failed at once.
    fn watch(self: &Arc<Self>, work: Work, said: Receiver<Said>) {
        let this = Arc::clone(self);
        let watched = std::thread::Builder::new()
            .name("lsp-work".into())
            .spawn(move || {
                let until = Instant::now() + MOMENT;
                let mut held = Vec::new();
                loop {
                    match said.recv_timeout(until.saturating_duration_since(Instant::now())) {
                        Ok(Said::End) => {
                            let failed =
                                |said: &Said| matches!(said, Said::Line(LogLevel::Error, _));
                            if !held.iter().any(failed) {
                                this.ended(&work, false);
                                return;
                            }
                            held.push(Said::End);
                            break;
                        }
                        Ok(other) => held.push(other),
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                this.show(work, held, said);
            });
        if let Err(error) = watched {
            tracing::warn!(%error, "the work of a language server is not shown");
        }
    }

    fn show(self: &Arc<Self>, work: Work, held: Vec<Said>, said: Receiver<Said>) {
        let Some(tasks) = self.tasks.get().and_then(Weak::upgrade) else {
            return;
        };
        let mut spec = TaskSpec::new("index.server", PluginId::platform());
        spec.params.insert("name".into(), json!(work.name));
        spec.cancellable = false;
        spec.project = Some(work.key.0.clone());
        if let Some(busy) = lock(&self.busy).get_mut(&work.key) {
            busy.shown.insert(work.token.clone());
        }
        self.tell(&work.key);
        let (this, own) = (Arc::clone(self), work.clone());
        let spawned = tasks.spawn(spec, move |task| {
            let outcome = follow(task, &own.name, held.into_iter().chain(said));
            this.ended(&own, outcome.is_err());
            outcome
        });
        if spawned.is_err() {
            self.ended(&work, false);
        }
    }

    fn ended(&self, work: &Work, failed: bool) {
        let changed = lock(&self.busy).get_mut(&work.key).is_some_and(|busy| {
            let shown = busy.shown.remove(&work.token);
            let other = if failed {
                busy.failed.insert(work.title.clone())
            } else {
                busy.failed.remove(&work.title)
            };
            shown || other
        });
        if changed {
            self.tell(&work.key);
        }
    }

    fn tell(&self, key: &Key) {
        if let Some(changed) = self.changed.get() {
            changed(key);
        }
    }
}

/// Tells `task` what the server says until its work ends.
fn follow(task: &TaskContext, name: &str, said: impl Iterator<Item = Said>) -> Result<Value> {
    let mut failed = false;
    for said in said {
        match said {
            Said::Progress(fraction) => task.progress(fraction, None),
            Said::Line(level, text) => {
                failed |= level == LogLevel::Error;
                for line in text.lines() {
                    task.log(level, line);
                }
            }
            Said::End if failed => {
                return Err(Error::new("language.server-work-failed").with("name", name));
            }
            Said::End => return Ok(Value::Null),
        }
    }
    // The server ended before its work did.
    Err(Error::cancelled())
}

#[cfg(test)]
#[path = "server_works_test.rs"]
mod tests;
