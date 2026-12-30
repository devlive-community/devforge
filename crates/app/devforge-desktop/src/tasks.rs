//! Background tasks, for the tasks panel: the platform's and those plugins run.
//!
//! Every change reaches the pages as `tasks/changed` (`{task}`) and every log line as
//! `tasks/log` (`{id, line}`). The page lists tasks (`tasks/list`), reads a task's log
//! (`tasks/logs {id, from}`), cancels one (`tasks/cancel {id}`) and forgets finished ones
//! (`tasks/clear`). Only the newest finished tasks are kept. A task of a project is only told to
//! and listed in the windows of that project; one without a project in all of them.
//!
//! A process plugin runs a task of its own by notifications, naming it with a key of its
//! choice: `task/start {key, title, params?, cancellable?, project?}` (project is its folder; title and steps are the plugin's
//! text keys), `task/progress {key, fraction?, step?}`, `task/log {key, level?, text}` and
//! `task/end {key, error?}`. When the user cancels it, the plugin gets the event
//! `platform.task.cancelled` (`{key}`) and the task ends as cancelled. A plugin that stops
//! leaves its tasks failed with `task.plugin-stopped`. A task started `retryable` that failed
//! can be started again (`tasks/retry {id}`): it leaves the panel and the plugin gets the
//! event `platform.task.retry` (`{key}`), to do the work again under the same key.
//!
//! A task never works in silence: each new step is a line of its log, and so is each download
//! made for it (see plugin_network.rs and plugin_resources.rs). A plugin's line is as it is, or
//! with `message: true` one of its texts (`text` is the key, `params` its parameters; `plugin`
//! names another plugin whose text it is).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use devforge_base::{Error, PluginId, Result};
use devforge_ext::{MessageBus, Scope};
use devforge_protocol::{Endpoint, Router};
use devforge_tasks::{
    LogLevel, LogMessage, TASK_EVENTS, TaskEvent, TaskId, TaskInfo, TaskManager, TaskSpec,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::projects::Shell;
use crate::sessions::{Listeners, from_value, lock, to_value};

pub const CHANGED: &str = "tasks/changed";
pub const LOG: &str = "tasks/log";
/// The event a plugin gets when the user cancels one of its tasks.
pub const CANCELLED_EVENT: &str = "platform.task.cancelled";
/// The event a plugin gets when the user starts one of its failed tasks again.
pub const RETRY_EVENT: &str = "platform.task.retry";
/// Finished tasks kept for the panel.
const KEEP_FINISHED: usize = 50;
/// Tasks running at once.
const MAX_PARALLEL: usize = 4;
/// How often a plugin's task looks for cancellation while it waits for the plugin.
const POLL: Duration = Duration::from_millis(100);

type CancelHook = Box<dyn Fn(&PluginId, &str) + Send + Sync>;

/// What a plugin says about one of its tasks.
#[derive(Debug)]
enum Remote {
    Progress {
        fraction: Option<f32>,
        step: Option<String>,
    },
    Log {
        level: LogLevel,
        text: String,
        message: Option<LogMessage>,
    },
    End(Result<Value>),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartParams {
    key: String,
    title: String,
    /// `null` (what a plugin without parameters sends) reads as none.
    #[serde(default)]
    params: Option<BTreeMap<String, Value>>,
    #[serde(default = "yes")]
    cancellable: bool,
    #[serde(default)]
    retryable: bool,
    #[serde(default)]
    project: Option<PathBuf>,
}

/// Whether a task of `project` concerns the window that shows `root`.
fn concerns(project: Option<&Path>, root: Option<&Path>) -> bool {
    project.is_none_or(|project| root.is_some_and(|root| project.starts_with(root)))
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProgressParams {
    key: String,
    #[serde(default)]
    fraction: Option<f32>,
    #[serde(default)]
    step: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LogParams {
    key: String,
    #[serde(default = "info")]
    level: LogLevel,
    text: String,
    /// Whether `text` is a text key, of `plugin` or the plugin itself.
    #[serde(default)]
    message: bool,
    #[serde(default)]
    plugin: Option<PluginId>,
    #[serde(default)]
    params: Option<BTreeMap<String, Value>>,
}

fn info() -> LogLevel {
    LogLevel::Info
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EndParams {
    key: String,
    #[serde(default)]
    error: Option<Error>,
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: TaskId,
}

#[derive(Debug, Deserialize)]
struct LogsParams {
    id: TaskId,
    #[serde(default)]
    from: u64,
}

type Running = Arc<Mutex<HashMap<(PluginId, String), Sender<Remote>>>>;

pub struct Tasks {
    manager: TaskManager,
    /// Owns the event subscription and the tasks.
    scope: Arc<Scope>,
    listeners: Arc<Listeners>,
    /// Plugins' tasks still running, by plugin and key.
    remote: Running,
    on_cancel: Arc<OnceLock<CancelHook>>,
    on_retry: OnceLock<CancelHook>,
    /// The plugin and key of plugins' tasks, running or finished.
    keys: Mutex<HashMap<TaskId, (PluginId, String)>>,
    /// Tasks forgotten while they ran: they leave the list once they finish.
    forgotten: Arc<Mutex<HashSet<TaskId>>>,
}

impl std::fmt::Debug for Tasks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tasks")
            .field("tasks", &self.manager.list().len())
            .finish_non_exhaustive()
    }
}

impl Default for Tasks {
    fn default() -> Self {
        Self::new()
    }
}

impl Tasks {
    pub fn new() -> Self {
        let bus = MessageBus::new("tasks");
        let scope = Scope::root("tasks");
        let listeners = Arc::new(Listeners::default());
        let manager = TaskManager::new(Arc::clone(&bus), MAX_PARALLEL);
        let (sink, pruning) = (Arc::clone(&listeners), manager.clone());
        let forgotten: Arc<Mutex<HashSet<TaskId>>> = Arc::default();
        let leaving = Arc::clone(&forgotten);
        let subscribed =
            bus.subscribe(&TASK_EVENTS, &scope, move |event: &TaskEvent| match event {
                TaskEvent::Changed { task } => {
                    sink.notify(CHANGED, json!({ "task": task }));
                    if task.state.is_finished() {
                        if lock(&leaving).remove(&task.id) && pruning.take(task.id).is_some() {
                            sink.notify(CHANGED, json!({}));
                        }
                        pruning.prune_finished(KEEP_FINISHED);
                    }
                }
                TaskEvent::Log { id, line } => sink.notify(LOG, json!({ "id": id, "line": line })),
            });
        if let Err(error) = subscribed {
            tracing::warn!(code = error.code(), %error, "task events do not reach the pages");
        }
        Self {
            manager,
            scope,
            listeners,
            remote: Arc::default(),
            on_cancel: Arc::default(),
            on_retry: OnceLock::new(),
            keys: Mutex::default(),
            forgotten,
        }
    }

    /// Who tells a plugin that the user cancelled one of its tasks.
    pub fn set_cancel_hook(&self, hook: impl Fn(&PluginId, &str) + Send + Sync + 'static) {
        let _ = self.on_cancel.set(Box::new(hook));
    }

    /// Who tells a plugin that the user starts one of its failed tasks again.
    pub fn set_retry_hook(&self, hook: impl Fn(&PluginId, &str) + Send + Sync + 'static) {
        let _ = self.on_retry.set(Box::new(hook));
    }

    /// Starts the failed task `id` again: it leaves the list and its plugin is told.
    /// `task.not-retryable` (`task`) for one that is not a failed, retryable plugin task.
    pub fn retry(&self, id: TaskId) -> Result<()> {
        let not_retryable = || Error::new("task.not-retryable").with("task", id.0);
        let failed = self.manager.list().into_iter().find(|t| t.id == id);
        let retryable = failed.is_some_and(|t| {
            t.spec.retryable && matches!(t.state, devforge_tasks::TaskState::Failed { .. })
        });
        let key = lock(&self.keys).get(&id).cloned();
        let (Some((plugin, key)), true) = (key, retryable) else {
            return Err(not_retryable());
        };
        self.manager.take(id).ok_or_else(not_retryable)?;
        lock(&self.keys).remove(&id);
        self.listeners.notify(CHANGED, json!({}));
        if let Some(hook) = self.on_retry.get() {
            hook(&plugin, &key);
        }
        Ok(())
    }

    /// Runs `work` as a task of the platform's.
    pub fn spawn(
        &self,
        spec: TaskSpec,
        work: impl FnOnce(&devforge_tasks::TaskContext) -> Result<Value> + Send + 'static,
    ) -> Result<TaskId> {
        self.manager.spawn(spec, &self.scope, work)
    }

    /// Every task, newest first.
    pub fn list(&self) -> Vec<TaskInfo> {
        let mut tasks = self.manager.list();
        tasks.sort_by_key(|t| std::cmp::Reverse(t.id));
        tasks
    }

    pub fn cancel(&self, id: TaskId) -> Result<()> {
        self.manager.cancel(id)
    }

    pub fn logs(&self, id: TaskId, from: u64) -> Vec<devforge_tasks::LogLine> {
        self.manager.logs(id, from)
    }

    /// Forgets the task `id`: now if it finished, else once it does.
    pub fn forget(&self, id: TaskId) {
        if self.manager.take(id).is_some() {
            self.listeners.notify(CHANGED, json!({}));
            return;
        }
        if self.manager.info(id).is_none() {
            return;
        }
        lock(&self.forgotten).insert(id);
        // It may have finished meanwhile, before it was marked.
        if self.manager.take(id).is_some() {
            lock(&self.forgotten).remove(&id);
            self.listeners.notify(CHANGED, json!({}));
        }
    }

    /// The tasks a window showing `root` lists, newest first.
    pub fn list_of(&self, root: Option<&Path>) -> Vec<TaskInfo> {
        let mut tasks = self.list();
        tasks.retain(|task| concerns(task.spec.project.as_deref(), root));
        tasks
    }

    /// Forgets the finished tasks a window showing `root` lists.
    pub fn clear(&self, root: Option<&Path>) {
        let mut listed = self.list_of(root).into_iter();
        let gone = listed
            .by_ref()
            .filter(|task| self.manager.take(task.id).is_some());
        if gone.count() > 0 {
            self.listeners.notify(CHANGED, json!({}));
        }
    }

    #[cfg(test)]
    pub fn wait(&self, id: TaskId) -> Option<TaskInfo> {
        self.manager.wait(id)
    }

    /// Starts `plugin`'s task `key`; `task.key.taken` (`key`) while one by that key runs.
    fn start_remote(&self, plugin: &PluginId, start: StartParams) -> Result<TaskId> {
        let entry = (plugin.clone(), start.key.clone());
        let (send, receive) = mpsc::channel::<Remote>();
        {
            let mut remote = lock(&self.remote);
            if remote.contains_key(&entry) {
                return Err(Error::new("task.key.taken").with("key", start.key.as_str()));
            }
            remote.insert(entry.clone(), send);
        }
        let mut spec = TaskSpec::new(&start.title, plugin.clone());
        spec.params = start.params.unwrap_or_default();
        spec.cancellable = start.cancellable;
        spec.retryable = start.retryable;
        spec.project = start.project;
        let (running, hook) = (Arc::clone(&self.remote), Arc::clone(&self.on_cancel));
        let finished_entry = entry.clone();
        let spawned = self.manager.spawn(spec, &self.scope, move |context| {
            let outcome = loop {
                match receive.recv_timeout(POLL) {
                    Ok(Remote::Progress { fraction, step }) => {
                        context.progress(fraction, step.as_deref());
                    }
                    Ok(Remote::Log {
                        level,
                        text,
                        message,
                    }) => match message {
                        Some(message) => context.say(level, &text, message),
                        None => context.log(level, text),
                    },
                    Ok(Remote::End(outcome)) => break outcome,
                    Err(RecvTimeoutError::Timeout) if context.token().is_cancelled() => {
                        if let Some(hook) = hook.get() {
                            hook(&entry.0, &entry.1);
                        }
                        break Err(Error::cancelled());
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        break Err(
                            Error::new("task.plugin-stopped").with("plugin", entry.0.as_str())
                        );
                    }
                }
            };
            lock(&running).remove(&entry);
            outcome
        });
        match &spawned {
            Ok(id) => {
                let mut keys = lock(&self.keys);
                // Those of tasks no longer listed go.
                let listed: std::collections::HashSet<TaskId> =
                    self.manager.list().into_iter().map(|t| t.id).collect();
                keys.retain(|id, _| listed.contains(id));
                keys.insert(*id, finished_entry);
            }
            Err(_) => {
                lock(&self.remote).remove(&finished_entry);
            }
        }
        spawned
    }

    fn tell(&self, plugin: &PluginId, key: &str, message: Remote) {
        let sender = lock(&self.remote)
            .get(&(plugin.clone(), key.to_string()))
            .cloned();
        match sender {
            // A task that just ended no longer listens.
            Some(sender) => {
                let _ = sender.send(message);
            }
            None => tracing::debug!(%plugin, key, "a plugin spoke of a task that is not running"),
        }
    }

    /// Logs the platform's text `text` in `plugin`'s task `key`.
    pub fn say(&self, plugin: &PluginId, key: &str, text: &str, params: &[(&str, String)]) {
        let params = params
            .iter()
            .map(|(name, value)| ((*name).to_string(), json!(value)))
            .collect();
        let line = Remote::Log {
            level: LogLevel::Info,
            text: text.to_string(),
            message: Some(LogMessage {
                plugin: Some(PluginId::platform()),
                params,
            }),
        };
        self.tell(plugin, key, line);
    }

    /// Handles a plugin's `task/*` notification; `false` if `method` is not one.
    pub fn plugin_notification(&self, plugin: &PluginId, method: &str, params: Value) -> bool {
        let handled: Result<()> = match method {
            "task/start" => from_value::<StartParams>(params)
                .and_then(|start| self.start_remote(plugin, start).map(|_| ())),
            "task/progress" => from_value::<ProgressParams>(params).map(|p| {
                self.tell(
                    plugin,
                    &p.key,
                    Remote::Progress {
                        fraction: p.fraction,
                        step: p.step,
                    },
                );
            }),
            "task/log" => from_value::<LogParams>(params).map(|p| {
                self.tell(
                    plugin,
                    &p.key,
                    Remote::Log {
                        level: p.level,
                        text: p.text,
                        message: p.message.then(|| LogMessage {
                            plugin: p.plugin,
                            params: p.params.unwrap_or_default(),
                        }),
                    },
                );
            }),
            "task/end" => from_value::<EndParams>(params).map(|p| {
                let outcome = p.error.map_or(Ok(Value::Null), Err);
                self.tell(plugin, &p.key, Remote::End(outcome));
            }),
            _ => return false,
        };
        if let Err(error) = handled {
            tracing::warn!(%plugin, method, code = error.code(), %error, "a plugin's task message failed");
        }
        true
    }

    /// Fails the tasks of plugins that no longer run.
    pub fn retain_plugins(&self, running: &[PluginId]) {
        lock(&self.remote).retain(|(plugin, _), _| running.contains(plugin));
    }

    /// Tells the session behind `endpoint`, that of `window`, about changes of the tasks that
    /// concern it and about log lines.
    pub fn listen(&self, window: &str, shell: Arc<dyn Shell>, endpoint: Endpoint) {
        let window = window.to_string();
        self.listeners.listen_to(endpoint, move |params| {
            let project = params["task"]["spec"]["project"].as_str().map(Path::new);
            concerns(project, shell.project_of(&window).as_deref())
        });
    }

    /// Adds the `tasks/*` methods to `router`.
    pub fn serve(
        self: &Arc<Self>,
        window: &str,
        shell: &Arc<dyn Shell>,
        router: &mut Router,
    ) -> Result<()> {
        let (this, of, label) = (Arc::clone(self), Arc::clone(shell), window.to_string());
        router.request("tasks/list", move |_params, _context| {
            to_value(&this.list_of(of.project_of(&label).as_deref()))
        })?;
        let this = Arc::clone(self);
        router.request("tasks/cancel", move |params, _context| {
            let params: IdParams = from_value(params)?;
            this.cancel(params.id)?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("tasks/logs", move |params, _context| {
            let params: LogsParams = from_value(params)?;
            to_value(&this.logs(params.id, params.from))
        })?;
        let this = Arc::clone(self);
        router.request("tasks/retry", move |params, _context| {
            let params: IdParams = from_value(params)?;
            this.retry(params.id)?;
            Ok(Value::Null)
        })?;
        let (this, of, label) = (Arc::clone(self), Arc::clone(shell), window.to_string());
        router.request("tasks/clear", move |_params, _context| {
            this.clear(of.project_of(&label).as_deref());
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "tasks_test.rs"]
mod tests;
