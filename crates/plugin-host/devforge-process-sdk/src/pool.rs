//! The threads that handle the IDE's requests and events.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread::JoinHandle;

use devforge_base::{Error, Result};
use serde_json::Value;

use crate::context::{Call, Cx};
use crate::serve::{Host, handle};
use crate::shared::SharedPlugin;

/// How the work is spread over threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Lanes {
    /// At most this many requests run at the same time.
    pub(crate) threads: usize,
    /// Events run in order on a thread of their own, never behind a request; otherwise they
    /// queue with the requests.
    pub(crate) events_apart: bool,
}

impl Lanes {
    /// One request or event at a time, in the order they came.
    pub(crate) const SERIAL: Self = Self {
        threads: 1,
        events_apart: false,
    };
}

/// Requests that run alone: the lifecycle, which nothing else may overlap.
const EXCLUSIVE: [&str; 4] = [
    "initialize",
    "plugin/activate",
    "plugin/deactivate",
    "shutdown",
];

/// Something the IDE asked or told the plugin.
pub(crate) enum Job {
    Request {
        call: Arc<Call>,
        method: String,
        params: Value,
    },
    Event {
        topic: String,
        event: Value,
    },
}

impl Job {
    fn exclusive(&self) -> bool {
        matches!(self, Self::Request { method, .. } if EXCLUSIVE.contains(&method.as_str()))
    }
}

#[derive(Default)]
struct State {
    jobs: VecDeque<Job>,
    /// Jobs taken and not finished.
    running: usize,
    /// One of them runs alone.
    exclusive: bool,
    threads: usize,
    /// Threads waiting for a job.
    idle: usize,
    closed: bool,
}

impl State {
    /// The next job that may start now, in order: one that runs alone waits for the others to
    /// finish, and holds back those after it.
    fn take(&mut self) -> Option<(Job, bool)> {
        if self.exclusive {
            return None;
        }
        let exclusive = self.jobs.front()?.exclusive();
        if exclusive && self.running > 0 {
            return None;
        }
        let job = self.jobs.pop_front()?;
        self.running += 1;
        self.exclusive = exclusive;
        Some((job, exclusive))
    }
}

struct Inner {
    plugin: Arc<dyn SharedPlugin>,
    host: Host,
    threads: usize,
    state: Mutex<State>,
    changed: Condvar,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn run(&self, job: Job) {
        match job {
            Job::Request {
                call,
                method,
                params,
            } => handle(&*self.plugin, &self.host, call, &method, params),
            Job::Event { topic, event } => {
                let cx = Cx::new(self.host.clone(), None);
                self.plugin.event(&cx, &topic, event);
            }
        }
    }
}

/// Takes jobs until the pool closes and has none left.
fn work(inner: &Inner) {
    loop {
        let (job, exclusive) = {
            let mut state = inner.state();
            loop {
                if let Some(taken) = state.take() {
                    break taken;
                }
                if state.closed && state.jobs.is_empty() {
                    state.threads -= 1;
                    return;
                }
                state.idle += 1;
                state = inner.changed.wait(state).unwrap_or_else(|p| p.into_inner());
                state.idle -= 1;
            }
        };
        inner.run(job);
        let mut state = inner.state();
        state.running -= 1;
        if exclusive {
            state.exclusive = false;
        }
        drop(state);
        inner.changed.notify_all();
    }
}

/// The thread that handles events in order, when they run apart.
struct EventLane {
    send: mpsc::Sender<(String, Value)>,
    thread: JoinHandle<()>,
}

/// Runs the plugin's jobs on up to [`Lanes::threads`] threads, started as needed.
pub(crate) struct Pool {
    inner: Arc<Inner>,
    events: Option<EventLane>,
}

fn spawn(name: &str, body: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(body)
        .map_err(|e| Error::new("process.spawn.failed").with("reason", e.to_string()))
}

impl Pool {
    pub(crate) fn start(plugin: Arc<dyn SharedPlugin>, host: Host, lanes: Lanes) -> Result<Self> {
        let events = if lanes.events_apart {
            let (send, receive) = mpsc::channel::<(String, Value)>();
            let (plugin, host) = (Arc::clone(&plugin), host.clone());
            let thread = spawn("plugin-events", move || {
                for (topic, event) in receive {
                    plugin.event(&Cx::new(host.clone(), None), &topic, event);
                }
            })?;
            Some(EventLane { send, thread })
        } else {
            None
        };
        Ok(Self {
            inner: Arc::new(Inner {
                plugin,
                host,
                threads: lanes.threads.max(1),
                state: Mutex::default(),
                changed: Condvar::new(),
                workers: Mutex::default(),
            }),
            events,
        })
    }

    /// Hands `job` to a thread, starting one when all are busy and there is room.
    pub(crate) fn submit(&self, job: Job) -> Result<()> {
        let job = match (job, &self.events) {
            (Job::Event { topic, event }, Some(lane)) => {
                return lane
                    .send
                    .send((topic, event))
                    .map_err(|_| Error::new("process.host.gone"));
            }
            (job, _) => job,
        };
        let mut state = self.inner.state();
        state.jobs.push_back(job);
        let start = state.idle == 0 && state.threads < self.inner.threads;
        if start {
            state.threads += 1;
        }
        drop(state);
        if start {
            let inner = Arc::clone(&self.inner);
            match spawn("plugin-worker", move || work(&inner)) {
                Ok(thread) => self
                    .inner
                    .workers
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push(thread),
                Err(error) => {
                    let mut state = self.inner.state();
                    state.threads -= 1;
                    // The threads already there take the job; without any, nothing would.
                    if state.threads == 0 {
                        return Err(error);
                    }
                }
            }
        }
        self.inner.changed.notify_one();
        Ok(())
    }

    /// Takes no more jobs, and returns once those already given are done.
    pub(crate) fn finish(self) {
        self.inner.state().closed = true;
        self.inner.changed.notify_all();
        if let Some(lane) = self.events {
            drop(lane.send);
            let _ = lane.thread.join();
        }
        let workers =
            std::mem::take(&mut *self.inner.workers.lock().unwrap_or_else(|p| p.into_inner()));
        for worker in workers {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
#[path = "pool_test.rs"]
mod tests;
