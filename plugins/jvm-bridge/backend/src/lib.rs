//! The JVM Bridge plugin's code. For now: the Java runtime the JVM sidecar runs on, a Java of
//! [`FEATURE`] or later already on this machine (see [`local`]) or the latest Eclipse Temurin
//! JDK of that version (see [`adoptium`]), downloaded into the plugin's data folder
//! (`DEVFORGE_PLUGIN_DATA`) apart from the user's JDKs (see [`runtime`]). Which one is the
//! user's choice, kept in the plugin's settings (see [`choice`]).
//!
//! [`JvmBridgePlugin::prepare`] answers the runtime in use; or asks the user, with a notice in
//! the windows of the project that needs one, whether to use the Java found on this machine or download one; or starts
//! downloading in the background as the cancellable task `runtime` (steps resolve, download,
//! unpack, verify). [`JvmBridgePlugin::wait`] waits for the answer or the download.
//!
//! [`JvmBridgePlugin::sidecar`] answers a running JVM sidecar (see [`sidecar`]) for a purpose,
//! started on that runtime with the package's `lib/sidecar.jar` and the services' jars; sidecars
//! left idle for [`IDLE`] are stopped, and all of them when the plugin stops.
//!
//! Plugins that depend on this one run their own Java code on it through its service (see
//! [`service`]).

pub mod adoptium;
pub mod archive;
pub mod choice;
pub mod local;
pub mod runtime;
pub mod service;
pub mod sidecar;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_native::chosen::asked;
use devforge_process_sdk::{
    Cx, DownloadRequest, Host, NOTICE_ACTION, NOTICE_DISMISSED, Plugin, Reply, SETTINGS_CHANGED,
    ServiceCall, TASK_CANCELLED, TASK_RETRY, Task,
};
use serde_json::{Value, json};

use crate::adoptium::{FEATURE, Machine, Release};
use crate::choice::{Choice, Decision, JAVA_HOME_KEY, Mode, RUNTIME_KEY};
use crate::local::LocalJava;
use crate::runtime::{Runtime, Steps};
use crate::sidecar::{Key, Launch, Notes, Pool, Sidecar};

/// The key of the installing task.
pub const TASK: &str = "runtime";
/// The notice asking which runtime to use.
pub const NOTICE: &str = "runtime-choice";
/// How long a sidecar may sit unused before it is stopped.
pub const IDLE: Duration = Duration::from_secs(5 * 60);
/// How often idle sidecars are looked for.
const REAP_EVERY: Duration = Duration::from_secs(30);
/// The implementation that finds the programs the settings name.
const SETTINGS: &str = "settings";

/// Where provisioning is.
#[derive(Debug, Clone, Default)]
enum State {
    #[default]
    Idle,
    Running,
    /// Waiting for the user to choose between this Java of the machine and a download.
    Asking(LocalJava),
    /// How the last run ended.
    Ended(std::result::Result<Runtime, Error>),
}

#[derive(Debug, Default)]
struct Shared {
    state: Mutex<State>,
    ended: Condvar,
    cancelled: AtomicBool,
    /// The projects the question is asked for, none for one that needs a runtime without any:
    /// the windows of others are not asked.
    asked: Mutex<BTreeSet<Option<PathBuf>>>,
    /// The runtime decided on, until the settings change.
    in_use: Mutex<Option<Runtime>>,
}

/// What [`JvmBridgePlugin::prepare`] answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prepared {
    Ready(Runtime),
    /// Installing, as the task with this key.
    Installing(String),
    /// Waiting for the user to choose a runtime.
    Asking,
}

/// Service calls in progress that may be cancelled, by caller and key.
type Cancels = Arc<Mutex<HashMap<(String, String), Arc<AtomicBool>>>>;

/// The JVM Bridge plugin as the IDE runs it. Clones share everything.
#[derive(Debug, Clone)]
pub struct JvmBridgePlugin {
    data: Option<PathBuf>,
    /// The plugin's package folder, which holds `lib/sidecar.jar`.
    dir: Option<PathBuf>,
    shared: Arc<Shared>,
    pool: Arc<Pool>,
    reaping: Arc<AtomicBool>,
    cancels: Cancels,
}

/// How often who waits for a runtime looks whether that was cancelled.
const LOOK_EVERY: Duration = Duration::from_millis(200);
/// What the caller's task says while it waits.
const WAITING_CHOICE: &str = "waiting.choice";
const WAITING_RUNTIME: &str = "waiting.runtime";
const STARTING: &str = "sidecar.starting";

/// Tells a text and its parameters.
pub type Say<'a> = dyn Fn(&str, Value) + 'a;

/// Who needs a runtime: whom the user is asked for, and who hears of the wait.
#[derive(Default)]
pub struct Need<'a> {
    /// The project it is for, or a file in it.
    pub project: Option<PathBuf>,
    /// Tells a text of this plugin.
    pub say: Option<&'a Say<'a>>,
    pub cancelled: Option<&'a dyn Fn() -> bool>,
}

impl std::fmt::Debug for Need<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Need")
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}

impl Need<'_> {
    fn tell(&self, text: &str, params: Value) {
        if let Some(say) = self.say {
            say(text, params);
        }
    }
}

/// Whether to use `java`, of this machine, or download a runtime.
fn question(java: &LocalJava) -> Value {
    json!({
        "id": NOTICE,
        "tone": "info",
        "message": "notice.runtime",
        "params": {
            "name": java.label(),
            "home": java.home.display().to_string(),
            "version": FEATURE,
        },
        "actions": [
            { "id": Mode::Local.as_str(), "label": "notice.runtime.local", "primary": true },
            { "id": Mode::Download.as_str(), "label": "notice.runtime.download" },
        ],
    })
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
        // A service's notes about a call go to whoever made it (see `serve`); the sidecar's own
        // log lines already reached the IDE's log.
        let notes: Notes = Arc::new(|_method: &str, _params: &Value| {});
        Self {
            data,
            dir,
            shared: Arc::default(),
            pool: Arc::new(Pool::new(IDLE, notes)),
            reaping: Arc::default(),
            cancels: Arc::default(),
        }
    }

    /// A running sidecar for `purpose`, with `services` (jars) on its class path and the JVM
    /// options `jvm_args`; started on
    /// `runtime` (see [`Self::ensure_runtime`]; the one in use may be decided anew any time) when
    /// none runs. Fails with `bridge.sidecar-missing` (`path`) when the package lacks the sidecar.
    pub fn sidecar(
        &self,
        runtime: &Runtime,
        purpose: &str,
        services: &[PathBuf],
        jvm_args: &[String],
    ) -> Result<Arc<Sidecar>> {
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
            classpath: services.to_vec(),
            jvm_args: jvm_args.to_vec(),
        };
        self.pool.get(&key, || {
            let mut classpath = vec![jar];
            classpath.extend(services.iter().cloned());
            Ok(Launch {
                java: runtime.java.clone(),
                classpath,
                jvm_args: jvm_args.to_vec(),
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

    /// The runtime the plugin downloaded, if any.
    pub fn installed(&self) -> Option<Runtime> {
        runtime::installed(self.data.as_deref()?)
    }

    /// The runtime decided on, else the one the plugin downloaded.
    pub fn in_use(&self) -> Option<Runtime> {
        lock(&self.shared.in_use)
            .clone()
            .or_else(|| self.installed())
    }

    /// What the plugin's settings say; the default when they cannot be read.
    fn choice(host: &Host) -> Choice {
        match host.settings(&[RUNTIME_KEY, JAVA_HOME_KEY]) {
            Ok(values) => Choice::from_settings(&values),
            Err(error) => {
                eprintln!("devforge-jvm-bridge: {}: {error}", error.code());
                Choice::default()
            }
        }
    }

    /// What to do now, as [`choice::decide`] says, looking at this machine only when needed.
    fn decision(&self, choice: &Choice) -> Decision {
        let own = self.installed();
        let chosen = (choice.mode == Mode::Local && !choice.java_home.is_empty())
            .then(|| local::inspect(Path::new(&choice.java_home)))
            .flatten();
        let looks = match choice.mode {
            Mode::Ask => own.is_none(),
            Mode::Local => chosen.is_none(),
            Mode::Download => false,
        };
        // A Java that does not start is no choice.
        let found: Vec<LocalJava> = if looks {
            local::find()
                .into_iter()
                .filter(|java| runtime::run_java(&java.java).is_ok())
                .collect()
        } else {
            Vec::new()
        };
        let chosen = chosen.filter(|java| runtime::run_java(&java.java).is_ok());
        choice::decide(choice, own, chosen, &found)
    }

    /// Asks which runtime to use, `java` of this machine or a download, in the windows of
    /// `project`; in all of them for what belongs to none.
    fn ask(&self, host: &Host, java: &LocalJava, project: Option<&Path>) -> Result<()> {
        if !lock(&self.shared.asked).insert(project.map(Path::to_path_buf)) {
            return Ok(());
        }
        match project {
            Some(project) => host.notice_project(project, question(java)),
            None => host.notice_everywhere(question(java)),
        }
    }

    /// Takes the question away wherever it is asked.
    fn answered(&self, host: &Host) {
        for project in std::mem::take(&mut *lock(&self.shared.asked)) {
            let _ = match project {
                Some(project) => host.clear_notice_project(&project, NOTICE),
                None => host.clear_notice_everywhere(NOTICE),
            };
        }
    }

    /// The runtime in use; or the user asked which to use; or the key of the task installing
    /// one (started now unless running).
    pub fn prepare(&self, host: &Host, project: Option<&Path>) -> Result<Prepared> {
        let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
        match &*state {
            State::Running => return Ok(Prepared::Installing(TASK.into())),
            State::Asking(java) => {
                self.ask(host, java, project)?;
                return Ok(Prepared::Asking);
            }
            _ => {}
        }
        if let Some(runtime) = lock(&self.shared.in_use).clone() {
            return Ok(Prepared::Ready(runtime));
        }
        match self.decision(&Self::choice(host)) {
            Decision::Use(runtime) => {
                *lock(&self.shared.in_use) = Some(runtime.clone());
                // Those waiting for the user's choice have it.
                *state = State::Ended(Ok(runtime.clone()));
                self.shared.ended.notify_all();
                return Ok(Prepared::Ready(runtime));
            }
            Decision::Ask(java) => {
                self.ask(host, &java, project)?;
                *state = State::Asking(java);
                return Ok(Prepared::Asking);
            }
            Decision::Download => {}
        }
        let data = self.data()?.to_path_buf();
        // The user may start it again from the tasks panel when it fails.
        let task =
            host.start_retryable_task(TASK, "task.runtime", json!({ "version": FEATURE }), true)?;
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
                    Ok(runtime) => {
                        *lock(&shared.in_use) = Some(runtime.clone());
                        task.succeed()
                    }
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

    /// Waits for the user's choice and a running installation to end: the runtime, or why
    /// there is none. Not on the plugin's worker (it would hold up the IDE's other calls), only
    /// on a thread of its own.
    pub fn wait(&self, need: &Need<'_>) -> Result<Runtime> {
        let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
        while matches!(*state, State::Running | State::Asking(_)) {
            if need.cancelled.is_some_and(|cancelled| cancelled()) {
                return Err(Error::cancelled());
            }
            let asking = matches!(*state, State::Asking(_));
            state = self
                .shared
                .ended
                .wait_timeout(state, LOOK_EVERY)
                .unwrap_or_else(|p| p.into_inner())
                .0;
            if asking && matches!(*state, State::Running) {
                need.tell(WAITING_RUNTIME, json!({ "version": FEATURE }));
            }
        }
        match &*state {
            State::Ended(outcome) => outcome.clone(),
            _ => self.in_use().ok_or_else(|| {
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

    /// The runtime in use, installed first (as the task [`TASK`]) when there is none. Waits:
    /// only on a thread of its own.
    pub fn ensure_runtime(&self, host: &Host, need: &Need<'_>) -> Result<Runtime> {
        let text = match self.prepare(host, need.project.as_deref())? {
            Prepared::Ready(runtime) => return Ok(runtime),
            Prepared::Installing(_) => WAITING_RUNTIME,
            Prepared::Asking => WAITING_CHOICE,
        };
        need.tell(text, json!({ "version": FEATURE }));
        self.wait(need)
    }

    /// The user answered the notice with `mode`: remembered in the settings, whose change
    /// carries on (see [`Self::settings_changed`]). On a thread of its own, as it asks the IDE.
    fn chosen(&self, host: &Host, mode: Mode) {
        let java = match &*self.shared.state.lock().unwrap_or_else(|p| p.into_inner()) {
            State::Asking(java) => java.clone(),
            _ => return,
        };
        let mut saved = host.set_setting(RUNTIME_KEY, json!(mode.as_str()));
        if saved.is_ok() && mode == Mode::Local {
            saved = host.set_setting(JAVA_HOME_KEY, json!(java.home.display().to_string()));
        }
        if let Err(error) = saved {
            eprintln!("devforge-jvm-bridge: {}: {error}", error.code());
        }
        // Also when the settings already said so and nothing changed.
        self.settings_changed(host);
    }

    /// The runtime settings changed: the runtime is decided again on next use, at once if the
    /// user was being asked and the settings now answer.
    fn settings_changed(&self, host: &Host) {
        let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
        *lock(&self.shared.in_use) = None;
        if !matches!(*state, State::Asking(_)) {
            return;
        }
        let choice = Self::choice(host);
        if choice.mode == Mode::Ask {
            return;
        }
        self.answered(host);
        *state = State::Idle;
        drop(state);
        if let Err(error) = self.prepare(host, None) {
            self.end(Err(error));
        }
    }

    /// Ends what those waiting wait for with `outcome`.
    fn end(&self, outcome: Result<Runtime>) {
        let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
        *state = State::Ended(outcome);
        self.shared.ended.notify_all();
    }

    /// Answers a call to the service `sidecar` (see [`service`]) on a thread of its own.
    fn serve(&self, host: &Host, call: &ServiceCall) -> Result<Value> {
        if call.implementation == service::RUNTIME_IMPLEMENTATION {
            return match call.method.as_str() {
                "get" => {
                    let args: service::GetArgs = service::parse(call.args.clone())?;
                    let say = |text: &str, params: Value| {
                        if let Some(key) = &args.key {
                            told(host, &call.caller.plugin, key, text, &params);
                        }
                    };
                    let need = Need {
                        project: args.project.clone(),
                        say: Some(&say),
                        cancelled: None,
                    };
                    Ok(json!(self.ensure_runtime(host, &need)?))
                }
                other => Err(Error::new("bridge.service-method").with("method", other)),
            };
        }
        match call.method.as_str() {
            "call" => {
                let args: service::CallArgs = service::parse(call.args.clone())?;
                let classpath = service::classpath(&call.caller.dir, &args.classpath)?;
                let exports = service::exports(&args.exports)?;
                let cancelled = Arc::new(AtomicBool::new(false));
                let entry = args
                    .key
                    .as_ref()
                    .map(|key| (call.caller.plugin.clone(), key.clone()));
                if let Some(entry) = &entry {
                    self.cancels_lock()
                        .insert(entry.clone(), Arc::clone(&cancelled));
                }
                let say = |text: &str, params: Value| {
                    if let Some(key) = &args.key {
                        told(host, &call.caller.plugin, key, text, &params);
                    }
                };
                let stopped = || cancelled.load(Ordering::SeqCst);
                let need = Need {
                    project: args.project.clone(),
                    say: Some(&say),
                    cancelled: Some(&stopped),
                };
                let outcome = self.ensure_runtime(host, &need).and_then(|runtime| {
                    if stopped() {
                        return Err(Error::cancelled());
                    }
                    say(STARTING, json!({ "java": runtime.home }));
                    let purpose = service::purpose_of(&call.caller.plugin, &args.purpose);
                    let sidecar = self.sidecar(&runtime, &purpose, &classpath, &exports)?;
                    // What the service tells about a call with a key (its log among it) goes
                    // to the caller, which shows it with that key's task.
                    let listener = entry.clone().map(|(caller, key)| -> Notes {
                        let host = host.clone();
                        Arc::new(move |method: &str, data: &Value| {
                            let note = json!({ "key": key, "method": method, "data": data });
                            let _ = host.note_caller(&caller, note);
                        })
                    });
                    sidecar.call_with(
                        &args.method,
                        args.params.clone(),
                        args.timeout(),
                        &|| cancelled.load(Ordering::SeqCst),
                        listener,
                    )
                });
                if let Some(entry) = &entry {
                    self.cancels_lock().remove(entry);
                }
                outcome
            }
            "cancel" => {
                let args: service::CancelArgs = service::parse(call.args.clone())?;
                if let Some(flag) = self
                    .cancels_lock()
                    .get(&(call.caller.plugin.clone(), args.key))
                {
                    flag.store(true, Ordering::SeqCst);
                }
                Ok(Value::Null)
            }
            other => Err(Error::new("bridge.service-method").with("method", other)),
        }
    }

    fn cancels_lock(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<(String, String), Arc<AtomicBool>>> {
        self.cancels.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// Has the task `key` of `caller` say this plugin's `text`.
fn told(host: &Host, caller: &str, key: &str, text: &str, params: &Value) {
    let data = json!({ "text": text, "params": params });
    let note = json!({ "key": key, "method": "$/say", "data": data });
    if let Err(error) = host.note_caller(caller, note) {
        eprintln!("devforge-jvm-bridge: {}: {error}", error.code());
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
            // The notice named it, and the user chose to download it.
            asked: true,
            ..DownloadRequest::default()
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
    fn deactivate(&self, _host: &Cx) -> Result<()> {
        self.pool.shutdown();
        Ok(())
    }

    fn call_extension(
        &self,
        _host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if (implementation, method) != (SETTINGS, "detect") {
            return Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method));
        }
        let choices: Vec<Value> = local::find()
            .iter()
            .map(|java| {
                let detail = format!("{} {}", java.product, java.version);
                json!({ "value": java.home, "detail": detail })
            })
            .collect();
        let uses = asked(&args).and_then(|home| local::inspect(&home));
        Ok(json!({ "choices": choices, "uses": uses.map(|java| java.home) }))
    }

    fn call_service(&self, host: &Cx, call: ServiceCall, reply: Reply) {
        if call.implementation != service::IMPLEMENTATION
            && call.implementation != service::RUNTIME_IMPLEMENTATION
        {
            reply.send(Err(Error::new("plugin.service.unsupported")
                .with("implementation", call.implementation)));
            return;
        }
        let (this, host) = (self.clone(), host.host().clone());
        // Calls take long (installing the runtime, the service's own work, up to an hour): on a
        // thread of their own, not one the plugin's other calls need. A failed spawn drops
        // `reply`, which answers the caller.
        let _ = std::thread::Builder::new()
            .name("jvm-bridge-service".into())
            .spawn(move || reply.send(this.serve(&host, &call)));
    }

    fn event(&self, host: &Cx, topic: &str, event: Value) {
        let text = |name: &str| event.get(name).and_then(Value::as_str).unwrap_or_default();
        match topic {
            NOTICE_ACTION if text("id") == NOTICE => {
                let mode = if text("action") == Mode::Local.as_str() {
                    Mode::Local
                } else {
                    Mode::Download
                };
                self.chosen(host, mode);
                return;
            }
            NOTICE_DISMISSED if text("id") == NOTICE => {
                // Asked again the next time a runtime is needed.
                if matches!(
                    *self.shared.state.lock().unwrap_or_else(|p| p.into_inner()),
                    State::Asking(_)
                ) {
                    self.answered(host);
                    self.end(Err(Error::new("bridge.runtime-undecided")));
                }
                return;
            }
            SETTINGS_CHANGED => {
                self.settings_changed(host);
                return;
            }
            _ => {}
        }
        if text("key") != TASK {
            return;
        }
        if topic == TASK_CANCELLED {
            self.shared.cancelled.store(true, Ordering::SeqCst);
        } else if topic == TASK_RETRY {
            // Installs again on a thread of its own; those waiting for it hear the outcome.
            if let Err(error) = self.prepare(host, None) {
                eprintln!("devforge-jvm-bridge: {}: {error}", error.code());
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
