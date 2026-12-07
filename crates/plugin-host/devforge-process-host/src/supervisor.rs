//! Keeps a process plugin running: restarts it after a crash with backoff and gives up when it
//! keeps crashing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use devforge_base::{Error, PluginId, Result};

use crate::connection::{HostHandler, ProcessPlugin};
use crate::launch::LaunchSpec;
use crate::restart::{CrashHistory, RestartDecision, RestartPolicy};

/// How often a running process is checked for exit.
const POLL: Duration = Duration::from_millis(50);

/// What happened to a supervised plugin. Delivered on the supervisor's thread.
#[derive(Debug, Clone)]
pub enum SupervisorEvent {
    /// The process ended without being asked to. `exit_code` is `None` when it was killed
    /// by a signal; `stderr` holds its last lines.
    Crashed {
        exit_code: Option<i32>,
        stderr: Vec<String>,
    },
    /// A restart is scheduled after `delay`.
    Restarting { attempt: u32, delay: Duration },
    /// A new process is running and initialized. It is not activated yet.
    Restarted { attempt: u32 },
    /// Starting the new process failed; it counts as another crash.
    RestartFailed { attempt: u32, error: Error },
    /// Too many crashes: the plugin stays stopped.
    GaveUp { crashes: u32 },
}

type Listener = Arc<dyn Fn(&PluginId, &SupervisorEvent) + Send + Sync>;

enum State {
    Running(Arc<ProcessPlugin>),
    Restarting { attempt: u32 },
    GaveUp { crashes: u32 },
    Stopped,
}

struct Inner {
    spec: LaunchSpec,
    host: Arc<dyn HostHandler>,
    listener: Listener,
    state: Mutex<State>,
    wake: Condvar,
    stopping: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

impl Inner {
    fn emit(&self, event: SupervisorEvent) {
        (self.listener)(&self.spec.plugin, &event);
    }

    /// Sleeps up to `duration`; returns early with `true` when the supervisor is stopping.
    fn sleep(&self, duration: Duration) -> bool {
        let deadline = Instant::now() + duration;
        let mut state = lock(&self.state);
        loop {
            if self.stopping.load(Ordering::Acquire) {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            state = self
                .wake
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }

    /// Records the monitor's state unless the supervisor is stopping, which owns it then.
    fn set(&self, state: State) {
        let mut current = lock(&self.state);
        if !self.stopping.load(Ordering::Acquire) {
            *current = state;
        }
    }
}

/// A process plugin under a restart policy.
pub struct Supervisor {
    inner: Arc<Inner>,
    monitor: Mutex<Option<thread::JoinHandle<()>>>,
}

impl std::fmt::Debug for Supervisor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Supervisor")
            .field("plugin", &self.inner.spec.plugin)
            .finish_non_exhaustive()
    }
}

impl Supervisor {
    /// Launches the plugin and starts watching it. A failing first launch is returned as an
    /// error and nothing is retried: there is nothing to recover yet.
    pub fn start(
        spec: LaunchSpec,
        host: Arc<dyn HostHandler>,
        policy: RestartPolicy,
        listener: impl Fn(&PluginId, &SupervisorEvent) + Send + Sync + 'static,
    ) -> Result<Self> {
        let plugin = Arc::new(ProcessPlugin::launch(&spec, Arc::clone(&host))?);
        let inner = Arc::new(Inner {
            spec,
            host,
            listener: Arc::new(listener),
            state: Mutex::new(State::Running(Arc::clone(&plugin))),
            wake: Condvar::new(),
            stopping: AtomicBool::new(false),
        });
        let monitor = thread::Builder::new()
            .name(format!("plugin-supervisor {}", inner.spec.plugin))
            .spawn({
                let inner = Arc::clone(&inner);
                move || monitor(&inner, plugin, CrashHistory::new(policy))
            })
            .map_err(|e| Error::new("process.spawn.failed").with("reason", e.to_string()))?;
        Ok(Self {
            inner,
            monitor: Mutex::new(Some(monitor)),
        })
    }

    pub fn id(&self) -> &PluginId {
        &self.inner.spec.plugin
    }

    /// The running instance. Fails with `process.restarting` while a restart is pending and
    /// with `process.restart.exhausted` once the supervisor gave up.
    pub fn plugin(&self) -> Result<Arc<ProcessPlugin>> {
        let id = self.id().as_str();
        match &*lock(&self.inner.state) {
            State::Running(plugin) => Ok(Arc::clone(plugin)),
            State::Restarting { attempt } => Err(Error::new("process.restarting")
                .with("plugin", id)
                .with("attempt", *attempt)),
            State::GaveUp { crashes } => Err(Error::new("process.restart.exhausted")
                .with("plugin", id)
                .with("crashes", *crashes)),
            State::Stopped => Err(Error::new("process.stopped").with("plugin", id)),
        }
    }

    /// Stops supervising and shuts the current process down. Idempotent.
    pub fn stop(&self) {
        self.inner.stopping.store(true, Ordering::Release);
        let current = {
            let mut state = lock(&self.inner.state);
            match std::mem::replace(&mut *state, State::Stopped) {
                State::Running(plugin) => Some(plugin),
                State::GaveUp { crashes } => {
                    *state = State::GaveUp { crashes };
                    None
                }
                _ => None,
            }
        };
        self.inner.wake.notify_all();
        if let Some(plugin) = current {
            plugin.shutdown();
        }
        if let Some(monitor) = lock(&self.monitor).take() {
            let _ = monitor.join();
        }
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Watches the running process and restarts it until stopped or out of budget.
fn monitor(inner: &Inner, mut plugin: Arc<ProcessPlugin>, mut history: CrashHistory) {
    loop {
        // Wait for the current process to end.
        let status = loop {
            if inner.sleep(POLL) {
                return;
            }
            if let Some(status) = plugin.exit_status() {
                break status;
            }
        };
        inner.emit(SupervisorEvent::Crashed {
            exit_code: status.code(),
            stderr: plugin.recent_stderr(),
        });
        // Launch until a process comes up or the budget is spent.
        loop {
            let (attempt, delay) = match history.record(Instant::now()) {
                RestartDecision::Restart { attempt, delay } => (attempt, delay),
                RestartDecision::GiveUp { crashes } => {
                    inner.set(State::GaveUp { crashes });
                    inner.emit(SupervisorEvent::GaveUp { crashes });
                    return;
                }
            };
            inner.set(State::Restarting { attempt });
            inner.emit(SupervisorEvent::Restarting { attempt, delay });
            if inner.sleep(delay) {
                return;
            }
            match ProcessPlugin::launch(&inner.spec, Arc::clone(&inner.host)) {
                Ok(next) => {
                    plugin = Arc::new(next);
                    {
                        let mut state = lock(&inner.state);
                        if inner.stopping.load(Ordering::Acquire) {
                            drop(state);
                            plugin.shutdown();
                            return;
                        }
                        *state = State::Running(Arc::clone(&plugin));
                    }
                    inner.emit(SupervisorEvent::Restarted { attempt });
                    break;
                }
                Err(error) => inner.emit(SupervisorEvent::RestartFailed { attempt, error }),
            }
        }
    }
}

#[cfg(test)]
#[path = "supervisor_test.rs"]
mod tests;
