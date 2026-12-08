//! The JVM Bridge plugin's code. For now: the Java runtime the JVM sidecar runs on (see
//! [`runtime`]), the latest Eclipse Temurin JRE of one Java version (see [`adoptium`]), kept in
//! the plugin's data folder (`DEVFORGE_PLUGIN_DATA`) apart from the user's JDKs.
//!
//! [`JvmBridgePlugin::prepare`] answers the runtime in use, or starts installing one in the
//! background as the cancellable task `runtime` (steps resolve, download, unpack, verify) and
//! answers its key; [`JvmBridgePlugin::wait`] waits for that to end.
//!
//! [`JvmBridgePlugin::sidecar`] answers a running JVM sidecar (see [`sidecar`]) for a purpose,
//! started on that runtime with the package's `lib/sidecar.jar` and the services' jars; sidecars
//! left idle for [`IDLE`] are stopped, and all of them when the plugin stops.

pub mod adoptium;
pub mod archive;
pub mod runtime;
pub mod sidecar;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_process_sdk::{DownloadRequest, Host, Plugin, TASK_CANCELLED, Task};
use serde_json::{Value, json};

use crate::adoptium::{FEATURE, Machine, Release};
use crate::runtime::{Runtime, Steps};
use crate::sidecar::{Key, Launch, Notes, Pool, Sidecar};

/// The key of the installing task.
pub const TASK: &str = "runtime";
/// How long a sidecar may sit unused before it is stopped.
pub const IDLE: Duration = Duration::from_secs(5 * 60);
/// How often idle sidecars are looked for.
const REAP_EVERY: Duration = Duration::from_secs(30);

/// Where provisioning is.
#[derive(Debug, Clone, Default)]
enum State {
    #[default]
    Idle,
    Running,
    /// How the last run ended.
    Ended(std::result::Result<Runtime, Error>),
}

#[derive(Debug, Default)]
struct Shared {
    state: Mutex<State>,
    ended: Condvar,
    cancelled: AtomicBool,
}

/// What [`JvmBridgePlugin::prepare`] answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prepared {
    Ready(Runtime),
    /// Installing, as the task with this key.
    Installing(String),
}

/// The JVM Bridge plugin as the IDE runs it.
#[derive(Debug)]
pub struct JvmBridgePlugin {
    data: Option<PathBuf>,
    /// The plugin's package folder, which holds `lib/sidecar.jar`.
    dir: Option<PathBuf>,
    shared: Arc<Shared>,
    pool: Arc<Pool>,
    reaping: AtomicBool,
}

impl Default for JvmBridgePlugin {
    fn default() -> Self {
        Self::with_dirs(None, None)
    }
}

impl JvmBridgePlugin {
    pub fn new() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        Self::with_dirs(var("DEVFORGE_PLUGIN_DATA"), var("DEVFORGE_PLUGIN_DIR"))
    }

    /// The plugin keeping its runtime in `data`.
    pub fn with_data(data: Option<PathBuf>) -> Self {
        Self::with_dirs(data, None)
    }

    /// The plugin keeping its runtime in `data`, installed in `dir`.
    pub fn with_dirs(data: Option<PathBuf>, dir: Option<PathBuf>) -> Self {
        // A service's notes about a call go to whoever made it (P4-14 on); log lines already
        // reached the IDE's log.
        let notes: Notes = Arc::new(|_method: &str, _params: &Value| {});
        Self {
            data,
            dir,
            shared: Arc::default(),
            pool: Arc::new(Pool::new(IDLE, notes)),
            reaping: AtomicBool::new(false),
        }
    }

    /// A running sidecar for `purpose`, with `services` (jars) on its class path; started on
    /// the runtime in use when none runs. Fails with `bridge.runtime-missing` before a runtime
    /// is installed (see [`Self::prepare`]) and `bridge.sidecar-missing` (`path`) when the
    /// package lacks the sidecar.
    pub fn sidecar(&self, purpose: &str, services: &[PathBuf]) -> Result<Arc<Sidecar>> {
        let runtime = self
            .installed()
            .ok_or_else(|| Error::new("bridge.runtime-missing"))?;
        let jar = self
            .dir
            .as_deref()
            .map(|dir| dir.join("lib").join("sidecar.jar"))
            .unwrap_or_default();
        if !jar.is_file() {
            return Err(
                Error::new("bridge.sidecar-missing").with("path", jar.display().to_string())
            );
        }
        self.start_reaping();
        let key = Key {
            purpose: purpose.to_string(),
            java: runtime.java.clone(),
        };
        self.pool.get(&key, || {
            let mut classpath = vec![jar];
            classpath.extend(services.iter().cloned());
            Ok(Launch {
                java: runtime.java.clone(),
                classpath,
                jvm_args: Vec::new(),
            })
        })
    }

    /// Looks for idle sidecars every [`REAP_EVERY`] from now on.
    fn start_reaping(&self) {
        if self.reaping.swap(true, Ordering::SeqCst) {
            return;
        }
        let pool = Arc::downgrade(&self.pool);
        let started = std::thread::Builder::new()
            .name("jvm-bridge-reaper".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(REAP_EVERY);
                    match pool.upgrade() {
                        Some(pool) => {
                            pool.reap();
                        }
                        None => return,
                    }
                }
            });
        if started.is_err() {
            self.reaping.store(false, Ordering::SeqCst);
        }
    }

    fn data(&self) -> Result<&Path> {
        self.data
            .as_deref()
            .ok_or_else(|| Error::new("bridge.no-data"))
    }

    /// The runtime in use, if any.
    pub fn installed(&self) -> Option<Runtime> {
        runtime::installed(self.data.as_deref()?)
    }

    /// The runtime in use, or the key of the task installing one (started now unless running).
    pub fn prepare(&self, host: &Host) -> Result<Prepared> {
        let data = self.data()?.to_path_buf();
        let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(runtime) = runtime::installed(&data) {
            return Ok(Prepared::Ready(runtime));
        }
        if matches!(*state, State::Running) {
            return Ok(Prepared::Installing(TASK.into()));
        }
        let task = host.start_task(TASK, "task.runtime", json!({ "version": FEATURE }), true)?;
        self.shared.cancelled.store(false, Ordering::SeqCst);
        *state = State::Running;
        drop(state);
        let shared = Arc::clone(&self.shared);
        let host = host.clone();
        let spawned = std::thread::Builder::new()
            .name("jvm-bridge-runtime".into())
            .spawn(move || {
                let steps = HostSteps {
                    host: &host,
                    task: &task,
                    shared: &shared,
                };
                let outcome = runtime::provision(&steps, &data);
                let _ = match &outcome {
                    Ok(_) => task.succeed(),
                    Err(error) => task.fail(error),
                };
                let mut state = shared.state.lock().unwrap_or_else(|p| p.into_inner());
                *state = State::Ended(outcome);
                shared.ended.notify_all();
            });
        if let Err(error) = spawned {
            *self.shared.state.lock().unwrap_or_else(|p| p.into_inner()) = State::Idle;
            return Err(Error::new("process.spawn.failed").with("reason", error.to_string()));
        }
        Ok(Prepared::Installing(TASK.into()))
    }

    /// Waits for a running installation to end: its runtime, or why it failed. Not on the
    /// plugin's worker (it would hold up the IDE's other calls), only on a thread of its own.
    pub fn wait(&self) -> Result<Runtime> {
        let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
        while matches!(*state, State::Running) {
            state = self
                .shared
                .ended
                .wait(state)
                .unwrap_or_else(|p| p.into_inner());
        }
        match &*state {
            State::Ended(outcome) => outcome.clone(),
            _ => self.installed().ok_or_else(|| {
                Error::new("bridge.runtime-invalid").with(
                    "dir",
                    self.data
                        .as_deref()
                        .unwrap_or(Path::new(""))
                        .display()
                        .to_string(),
                )
            }),
        }
    }
}

/// Provisioning through the IDE: the catalog and the download go through its network settings,
/// progress shows on the task.
struct HostSteps<'a> {
    host: &'a Host,
    task: &'a Task,
    shared: &'a Shared,
}

impl Steps for HostSteps<'_> {
    fn step(&self, step: &str) {
        let _ = self.task.progress(None, Some(step));
    }

    fn release(&self) -> Result<Release> {
        let machine = Machine::current();
        let read = self
            .host
            .fetch(&adoptium::latest_url(FEATURE, &machine), None)?;
        if read.status != 200 {
            return Err(
                Error::new("bridge.catalog-unreachable").with("status", read.status.to_string())
            );
        }
        adoptium::parse_latest(&read.text, &machine)
    }

    fn download(&self, release: &Release, path: &str) -> Result<PathBuf> {
        let done = self.host.download(&DownloadRequest {
            url: release.url.clone(),
            path: path.to_string(),
            checksum: Some(json!({ "algorithm": "sha256", "value": release.sha256 })),
            size: release.size,
            task: Some(self.task.key().to_string()),
            on_behalf_of: None,
        })?;
        Ok(PathBuf::from(done.path))
    }

    fn cancelled(&self) -> bool {
        self.shared.cancelled.load(Ordering::SeqCst)
    }

    fn check(&self, java: &Path) -> Result<()> {
        runtime::run_java(java)
    }
}

impl Plugin for JvmBridgePlugin {
    fn deactivate(&mut self, _host: &Host) -> Result<()> {
        self.pool.shutdown();
        Ok(())
    }

    fn event(&mut self, _host: &Host, topic: &str, event: Value) {
        if topic == TASK_CANCELLED && event.get("key").and_then(Value::as_str) == Some(TASK) {
            self.shared.cancelled.store(true, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
