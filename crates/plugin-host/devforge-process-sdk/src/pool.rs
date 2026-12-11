//! The threads that handle the IDE's requests and events.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use devforge_base::{Error, Result};
use serde_json::Value;

use crate::context::{Call, Cx};
use crate::serve::Plugin;
use crate::serve::{Host, handle, isolated};

/// How the work is spread over threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Lanes {
    /// At most this many requests run at the same time, not counting those waiting on the IDE
    /// when `grow`.
    pub(crate) threads: usize,
    /// Events run in order on a thread of their own, never behind a request; otherwise they
    /// queue with the requests.
    pub(crate) events_apart: bool,
    /// A thread waiting for the IDE's answer gives its place up: when requests queue, another
    /// thread starts, up to [`MAX_THREADS`]. The IDE may need the plugin to answer it first.
    pub(crate) grow: bool,
}

impl Lanes {
    /// One request or event at a time, in the order they came.
    pub(crate) const SERIAL: Self = Self {
        threads: 1,
        events_apart: false,
        grow: false,
    };
}

impl Lanes {
    /// Several requests at a time, as many as the machine has cores (from 4 to 16, or
    /// `DEVFORGE_PLUGIN_THREADS`); events apart; growing while threads wait on the IDE.
    pub(crate) fn concurrent() -> Self {
        let cores = std::thread::available_parallelism().map_or(4, usize::from);
        let threads = std::env::var("DEVFORGE_PLUGIN_THREADS")
            .ok()
            .and_then(|threads| threads.trim().parse::<usize>().ok())
            .filter(|threads| *threads > 0)
            .unwrap_or_else(|| cores.clamp(4, 16));
        Self {
            threads: threads.min(MAX_THREADS),
            events_apart: true,
            grow: true,
        }
    }
}

/// The most threads requests run on, those waiting on the IDE included.
pub(crate) const MAX_THREADS: usize = 64;

/// How long a thread beyond [`Lanes::threads`] stays without work before it ends.
const IDLE: Duration = Duration::from_secs(10);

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
    /// Threads waiting for the IDE.
    blocked: usize,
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
    plugin: Arc<dyn Plugin>,
    host: Host,
    /// Threads that may work at the same time.
    threads: usize,
    /// Threads there may be, counting those waiting on the IDE.
    most: usize,
    state: Mutex<State>,
    changed: Condvar,
    workers: Mutex<Vec<JoinHandle<()>>>,
    /// Whether it was said that requests wait because [`Self::most`] threads are busy.
    warned: AtomicBool,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Whether a queued request needs another thread: none is free, and fewer than
    /// [`Self::threads`] work. Counts it as started when so.
    fn claim_thread(&self, state: &mut State) -> bool {
        let busy = state.jobs.is_empty() || state.exclusive || state.idle > 0;
        if busy || state.threads - state.blocked >= self.threads {
            return false;
        }
        if state.threads >= self.most {
            if !self.warned.swap(true, Ordering::Relaxed) {
                eprintln!(
                    "devforge-process-sdk: {} threads are busy; {} requests wait",
                    state.threads,
                    state.jobs.len()
                );
            }
            return false;
        }
        state.threads += 1;
        true
    }

    /// Starts a thread [`Self::claim_thread`] counted.
    fn start_thread(self: &Arc<Self>) -> Result<()> {
        let inner = Arc::clone(self);
        match spawn("plugin-worker", move || work(&inner)) {
            Ok(thread) => {
                let mut workers = self.workers.lock().unwrap_or_else(|p| p.into_inner());
                workers.retain(|worker| !worker.is_finished());
                workers.push(thread);
                Ok(())
            }
            Err(error) => {
                let mut state = self.state();
                state.threads -= 1;
                // The threads already there take the job; without any, nothing would.
                if state.threads == 0 {
                    Err(error)
                } else {
                    Ok(())
                }
            }
        }
    }

    fn run(&self, job: Job) {
        match job {
            Job::Request {
                call,
                method,
                params,
            } => handle(&*self.plugin, &self.host, call, &method, params),
            Job::Event { topic, event } => event_isolated(&*self.plugin, &self.host, &topic, event),
        }
    }
}

thread_local! {
    /// The pool the calling thread works for.
    static POOL: RefCell<Weak<Inner>> = const { RefCell::new(Weak::new()) };
}

/// Marks the calling thread, if it works for a pool, as waiting for the IDE until dropped: it
/// does not count against the threads that may work, so the pool may start another for the
/// requests that queue meanwhile.
pub(crate) struct Blocked(Option<Arc<Inner>>);

impl Blocked {
    pub(crate) fn begin() -> Self {
        let Some(inner) = POOL.with(|pool| pool.borrow().upgrade()) else {
            return Self(None);
        };
        let start = {
            let mut state = inner.state();
            state.blocked += 1;
            inner.claim_thread(&mut state)
        };
        if start {
            // Without a new thread the requests still run, once a thread is free.
            let _ = inner.start_thread();
        }
        Self(Some(inner))
    }
}

impl Drop for Blocked {
    fn drop(&mut self) {
        if let Some(inner) = self.0.take() {
            inner.state().blocked -= 1;
        }
    }
}

/// Hands the plugin an event; a panic in it is only written down.
fn event_isolated(plugin: &dyn Plugin, host: &Host, topic: &str, event: Value) {
    let cx = Cx::new(host.clone(), None);
    let _ = isolated(topic, || plugin.event(&cx, topic, event));
}

/// Takes jobs until the pool closes and has none left; a thread beyond those that may work
/// at the same time ends once it has nothing to do for a while.
fn work(inner: &Arc<Inner>) {
    POOL.with(|pool| *pool.borrow_mut() = Arc::downgrade(inner));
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
                let (woken, waited) = inner
                    .changed
                    .wait_timeout(state, IDLE)
                    .unwrap_or_else(|p| p.into_inner());
                state = woken;
                state.idle -= 1;
                if waited.timed_out() && state.threads > inner.threads && state.jobs.is_empty() {
                    state.threads -= 1;
                    return;
                }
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
    pub(crate) fn start(plugin: Arc<dyn Plugin>, host: Host, lanes: Lanes) -> Result<Self> {
        let events = if lanes.events_apart {
            let (send, receive) = mpsc::channel::<(String, Value)>();
            let (plugin, host) = (Arc::clone(&plugin), host.clone());
            let thread = spawn("plugin-events", move || {
                for (topic, event) in receive {
                    event_isolated(&*plugin, &host, &topic, event);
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
                most: if lanes.grow {
                    MAX_THREADS.max(lanes.threads)
                } else {
                    lanes.threads.max(1)
                },
                state: Mutex::default(),
                changed: Condvar::new(),
                workers: Mutex::default(),
                warned: AtomicBool::new(false),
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
        let start = self.inner.claim_thread(&mut state);
        drop(state);
        if start {
            self.inner.start_thread()?;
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
