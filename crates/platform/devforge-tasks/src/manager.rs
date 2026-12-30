//! The task manager.

use std::collections::{BTreeMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_ext::{MessageBus, Scope, Topic};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Log lines kept per task; older lines are dropped (the count is kept).
const LOG_CAPACITY: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TaskId(pub u64);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSpec {
    /// Translation key of the title, e.g. `task.import-project`.
    pub title: String,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    pub plugin: PluginId,
    /// Whether the user may cancel it from the UI.
    #[serde(default = "yes")]
    pub cancellable: bool,
    /// Whether the user may start it again from the UI once it failed.
    #[serde(default)]
    pub retryable: bool,
    /// The project it is for; none for what concerns the whole application.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<PathBuf>,
}

fn yes() -> bool {
    true
}

impl TaskSpec {
    pub fn new(title: &str, plugin: PluginId) -> Self {
        Self {
            title: title.to_string(),
            params: BTreeMap::new(),
            plugin,
            cancellable: true,
            retryable: false,
            project: None,
        }
    }

    /// Makes it a task of the project at `root`.
    #[must_use]
    pub fn of(mut self, root: &Path) -> Self {
        self.project = Some(root.to_path_buf());
        self
    }

    #[must_use]
    pub fn param(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.params.insert(key.to_string(), value.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum TaskState {
    Queued,
    Running,
    Succeeded { result: Value },
    Failed { error: Error },
    Cancelled,
}

impl TaskState {
    pub fn is_finished(&self) -> bool {
        matches!(
            self,
            Self::Succeeded { .. } | Self::Failed { .. } | Self::Cancelled
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub seq: u64,
    pub at_ms: i64,
    pub level: LogLevel,
    pub text: String,
    /// Set for a line in the user's language: `text` is then a translation key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<LogMessage>,
}

/// What a line's translation key is looked up with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogMessage {
    /// Whose text it is, when not that of the task's plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<PluginId>,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInfo {
    pub id: TaskId,
    pub spec: TaskSpec,
    pub state: TaskState,
    /// 0.0–1.0, `None` while indeterminate.
    pub progress: Option<f32>,
    /// Translation key of the current step.
    pub step: Option<String>,
    pub created_ms: i64,
    pub started_ms: Option<i64>,
    pub finished_ms: Option<i64>,
    pub log_count: u64,
    /// The newest line of its log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<LogLine>,
    /// Counts its changes, whose notices may arrive out of order.
    #[serde(default)]
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum TaskEvent {
    Changed { task: Box<TaskInfo> },
    Log { id: TaskId, line: LogLine },
}

pub const TASK_EVENTS: Topic<TaskEvent> = Topic::new("platform.tasks");

struct Record {
    info: TaskInfo,
    logs: VecDeque<LogLine>,
    token: CancellationToken,
}

#[derive(Default)]
struct State {
    tasks: BTreeMap<TaskId, Record>,
    running: usize,
    next_id: u64,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    bus: Arc<MessageBus>,
    max_parallel: usize,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Applies `update` to a task and publishes the new info.
    fn update(&self, id: TaskId, update: impl FnOnce(&mut TaskInfo)) {
        let info = {
            let mut state = self.lock();
            let Some(record) = state.tasks.get_mut(&id) else {
                return;
            };
            update(&mut record.info);
            record.info.revision += 1;
            record.info.clone()
        };
        self.changed.notify_all();
        let _ = self.bus.publish(
            &TASK_EVENTS,
            &TaskEvent::Changed {
                task: Box::new(info),
            },
        );
    }
}

/// Handle given to the running work.
pub struct TaskContext {
    id: TaskId,
    token: CancellationToken,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for TaskContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskContext")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl TaskContext {
    pub fn id(&self) -> TaskId {
        self.id
    }

    pub fn token(&self) -> &CancellationToken {
        &self.token
    }

    /// Fails with the cancellation error once the task is cancelled.
    pub fn check_cancelled(&self) -> Result<()> {
        self.token.check()
    }

    /// How far it got, and the step it is at (a translation key), which its log tells too.
    pub fn progress(&self, fraction: Option<f32>, step: Option<&str>) {
        let fraction = fraction.map(|f| f.clamp(0.0, 1.0));
        let mut new_step = false;
        self.shared.update(self.id, |info| {
            info.progress = fraction;
            if let Some(step) = step {
                new_step = info.step.as_deref() != Some(step);
                info.step = Some(step.to_string());
            }
        });
        if let Some(step) = step.filter(|_| new_step) {
            self.say(LogLevel::Info, step, LogMessage::default());
        }
    }

    pub fn log(&self, level: LogLevel, text: impl Into<String>) {
        self.add(level, text.into(), None);
    }

    /// Logs a line in the user's language.
    pub fn say(&self, level: LogLevel, key: &str, message: LogMessage) {
        self.add(level, key.to_string(), Some(message));
    }

    fn add(&self, level: LogLevel, text: String, message: Option<LogMessage>) {
        let line = {
            let mut state = self.shared.lock();
            let Some(record) = state.tasks.get_mut(&self.id) else {
                return;
            };
            let line = LogLine {
                seq: record.info.log_count,
                at_ms: now_ms(),
                level,
                text,
                message,
            };
            record.info.log_count += 1;
            record.info.last = Some(line.clone());
            if record.logs.len() == LOG_CAPACITY {
                record.logs.pop_front();
            }
            record.logs.push_back(line.clone());
            line
        };
        let _ = self
            .shared
            .bus
            .publish(&TASK_EVENTS, &TaskEvent::Log { id: self.id, line });
    }

    pub fn info(&self, text: impl Into<String>) {
        self.log(LogLevel::Info, text);
    }
}

#[derive(Clone)]
pub struct TaskManager {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for TaskManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskManager").finish_non_exhaustive()
    }
}

impl TaskManager {
    pub fn new(bus: Arc<MessageBus>, max_parallel: usize) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State::default()),
                changed: Condvar::new(),
                bus,
                max_parallel: max_parallel.max(1),
            }),
        }
    }

    /// Starts `work` on a background thread. The task is cancelled when `scope` is disposed.
    pub fn spawn(
        &self,
        spec: TaskSpec,
        scope: &Scope,
        work: impl FnOnce(&TaskContext) -> Result<Value> + Send + 'static,
    ) -> Result<TaskId> {
        if scope.is_disposed() {
            return Err(Error::new("task.scope.disposed").with("scope", scope.path()));
        }
        let token = scope.token().child();
        let id = {
            let mut state = self.shared.lock();
            state.next_id += 1;
            let id = TaskId(state.next_id);
            state.tasks.insert(
                id,
                Record {
                    info: TaskInfo {
                        id,
                        spec,
                        state: TaskState::Queued,
                        progress: None,
                        step: None,
                        created_ms: now_ms(),
                        started_ms: None,
                        finished_ms: None,
                        log_count: 0,
                        last: None,
                        revision: 0,
                    },
                    logs: VecDeque::new(),
                    token: token.clone(),
                },
            );
            id
        };
        self.shared.update(id, |_| {});
        let context = TaskContext {
            id,
            token,
            shared: Arc::clone(&self.shared),
        };
        std::thread::Builder::new()
            .name(format!("devforge-task-{}", id.0))
            .spawn(move || run(context, work))
            .map_err(|err| Error::new("task.spawn-failed").with("reason", err.to_string()))?;
        Ok(id)
    }

    /// Requests cancellation; the work stops at its next check.
    pub fn cancel(&self, id: TaskId) -> Result<()> {
        let state = self.shared.lock();
        let record = state
            .tasks
            .get(&id)
            .ok_or_else(|| Error::new("task.not-found").with("task", id.0))?;
        if !record.info.spec.cancellable {
            return Err(Error::new("task.not-cancellable").with("task", id.0));
        }
        record.token.cancel();
        drop(state);
        self.shared.changed.notify_all();
        Ok(())
    }

    pub fn info(&self, id: TaskId) -> Option<TaskInfo> {
        self.shared.lock().tasks.get(&id).map(|r| r.info.clone())
    }

    pub fn list(&self) -> Vec<TaskInfo> {
        self.shared
            .lock()
            .tasks
            .values()
            .map(|r| r.info.clone())
            .collect()
    }

    /// Retained log lines with `seq >= from` (for catching up after reconnecting).
    pub fn logs(&self, id: TaskId, from: u64) -> Vec<LogLine> {
        self.shared
            .lock()
            .tasks
            .get(&id)
            .map_or_else(Vec::new, |r| {
                r.logs
                    .iter()
                    .filter(|line| line.seq >= from)
                    .cloned()
                    .collect()
            })
    }

    /// Blocks until the task has finished and returns its final info.
    pub fn wait(&self, id: TaskId) -> Option<TaskInfo> {
        let mut state = self.shared.lock();
        loop {
            let info = state.tasks.get(&id)?.info.clone();
            if info.state.is_finished() {
                return Some(info);
            }
            state = self
                .shared
                .changed
                .wait(state)
                .unwrap_or_else(|p| p.into_inner());
        }
    }

    /// Drops the oldest finished tasks past the newest `keep` and returns them with their
    /// retained logs.
    pub fn prune_finished(&self, keep: usize) -> Vec<(TaskInfo, Vec<LogLine>)> {
        let mut state = self.shared.lock();
        let mut finished: Vec<(i64, TaskId)> = state
            .tasks
            .iter()
            .filter(|(_, r)| r.info.state.is_finished())
            .map(|(id, r)| (r.info.finished_ms.unwrap_or_default(), *id))
            .collect();
        // Newest first; ties broken by the later id.
        finished.sort_by(|a, b| b.cmp(a));
        finished
            .into_iter()
            .skip(keep)
            .filter_map(|(_, id)| state.tasks.remove(&id))
            .map(|record| (record.info, record.logs.into_iter().collect()))
            .collect()
    }

    /// Drops the finished task `id` from memory and returns it; `None` while it runs or when
    /// it is not there.
    pub fn take(&self, id: TaskId) -> Option<TaskInfo> {
        let mut state = self.shared.lock();
        if !state.tasks.get(&id)?.info.state.is_finished() {
            return None;
        }
        state.tasks.remove(&id).map(|record| record.info)
    }

    /// Drops finished tasks from memory and returns them with their retained logs.
    pub fn take_finished(&self) -> Vec<(TaskInfo, Vec<LogLine>)> {
        let mut state = self.shared.lock();
        let finished: Vec<TaskId> = state
            .tasks
            .iter()
            .filter(|(_, r)| r.info.state.is_finished())
            .map(|(id, _)| *id)
            .collect();
        finished
            .into_iter()
            .filter_map(|id| state.tasks.remove(&id))
            .map(|record| (record.info, record.logs.into_iter().collect()))
            .collect()
    }
}

fn run(context: TaskContext, work: impl FnOnce(&TaskContext) -> Result<Value>) {
    let shared = Arc::clone(&context.shared);
    // Wait for a free slot (or cancellation while queued).
    {
        let mut state = shared.lock();
        while state.running >= shared.max_parallel && !context.token.is_cancelled() {
            // Timed: scope disposal cancels the token without signalling the condvar.
            state = shared
                .changed
                .wait_timeout(state, std::time::Duration::from_millis(100))
                .map_or_else(|p| p.into_inner().0, |(guard, _)| guard);
        }
        if context.token.is_cancelled() {
            drop(state);
            finish(&shared, context.id, TaskState::Cancelled);
            return;
        }
        state.running += 1;
    }
    shared.update(context.id, |info| {
        info.state = TaskState::Running;
        info.started_ms = Some(now_ms());
    });
    let outcome = catch_unwind(AssertUnwindSafe(|| work(&context)));
    let final_state = match outcome {
        Ok(Ok(result)) => TaskState::Succeeded { result },
        Ok(Err(error)) if error.code() == Error::cancelled().code() => TaskState::Cancelled,
        Ok(Err(error)) => TaskState::Failed { error },
        Err(_) => TaskState::Failed {
            error: Error::new("task.panicked"),
        },
    };
    shared.lock().running -= 1;
    finish(&shared, context.id, final_state);
}

fn finish(shared: &Shared, id: TaskId, state: TaskState) {
    shared.update(id, |info| {
        if matches!(state, TaskState::Succeeded { .. }) {
            info.progress = Some(1.0);
        }
        info.state = state;
        info.finished_ms = Some(now_ms());
    });
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "manager_test.rs"]
mod tests;
