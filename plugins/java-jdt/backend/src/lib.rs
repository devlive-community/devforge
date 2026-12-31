//! The Java language server plugin (`org.devlive.devforge.java-jdt`): Eclipse JDT LS for the
//! Java files of project windows, until the IDE's own Java support takes over.
//!
//! The plugin declares the language server `jdtls` for `.java` files; the IDE asks its code
//! `launch` (`{project, server}`) the first time a window of a project opens one. The server is
//! not shipped with the plugin: it is the plugin resource `jdtls`, downloaded the first time it
//! is needed, and it runs on the JVM Bridge's Java runtime (the service
//! `devforge:jvm-bridge/runtime@1.0.0`), installed then too if need be. Until both are there
//! `launch` answers `waiting`, the task `prepare` shows how far it got, and the plugin starts
//! the waiting servers (`language/start`) once they are. A failure is answered to the next
//! `launch`, and the one after that prepares again. The task can be retried from the tasks
//! panel: preparing again, then starting the servers that could not start.
//!
//! The project model is the server's (see [`settings`]): handed over in `launch` and again
//! with `language/configure` whenever the IDE's model of a project with a running server
//! changes (`platform.workspace.changed`). So are the JDKs the toolchains plugin knows (its
//! service [`TOOLCHAINS`]), the one it gave the project the default.
//!
//! Other plugins extend the server. A plugin contributing to the extension point
//! [`BUNDLES_POINT`] names a jar resource of its own (`resource = "<id>"`, an OSGi bundle for
//! JDT LS): it is downloaded on that plugin's behalf while the server is prepared and loaded
//! with the server (`bundles`); a new contribution prepares again. One that cannot be had is
//! left out. Plugins depending on this one run the server's commands with the service
//! [`COMMANDS`]: `execute` (`{project, command, arguments?}`) answers what the server's
//! `workspace/executeCommand` does, the server started first if need be.
//!
//! Errors: `jdt.no-data`, `jdt.server-broken` (`dir`), `jdt.platform-unsupported` (`os`,
//! `arch`), `jdt.runtime-invalid`, `jdt.runtime-too-old` (`version`, `needed`), and those of the resource download and the runtime.

pub mod classfile;
pub mod launch;
pub mod located;
pub mod settings;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, Plugin, PluginMutex, PluginMutexGuard, Reply, ServiceCall};
use serde_json::{Value, json};

use crate::launch::{Bundle, Prepared, launch};
use crate::settings::Model;

/// The language server's id in `plugin.toml`.
pub const SERVER: &str = "jdtls";
/// Its implementation, asked `launch`.
pub const IMPLEMENTATION: &str = "jdtls";
/// The plugin resource holding the server.
pub const RESOURCE: &str = "jdtls";
/// The task preparing it.
pub const TASK: &str = "prepare";
/// The service lending the Java runtime it runs on.
pub const RUNTIME: &str = "devforge:jvm-bridge/runtime@1.0.0";
/// What tells of the JDK of a project and leads classes back to their archives.
const LIBRARIES: &str = "libraries";
/// The service of the JDKs on this machine, and which one a project was given.
pub const TOOLCHAINS: &str = "devforge:toolchains/registry@1.0.0";
/// How long reading them may take.
const TOOLCHAINS_TIMEOUT: Duration = Duration::from_secs(10);
/// The extension point other plugins name their bundles at.
pub const BUNDLES_POINT: &str = "org.devlive.devforge.java-jdt.bundles";
/// The service running the server's commands, and its implementation.
pub const COMMANDS: &str = "devforge:java-jdt/commands@1.0.0";
const COMMANDS_IMPLEMENTATION: &str = "commands";
/// How long a command may take, the server's start included.
const EXECUTE_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// What tells the plugin a project's model changed.
pub const WORKSPACE_CHANGED: &str = "platform.workspace.changed";
/// How long downloading the server and installing the runtime may take.
const PREPARE_TIMEOUT: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Default)]
struct State {
    prepared: Option<Prepared>,
    preparing: bool,
    /// Why preparing failed, told to the next `launch`.
    failed: Option<Error>,
    /// Projects whose server waits for the preparation.
    waiting: BTreeSet<PathBuf>,
    /// Projects whose server waited for a preparation that failed, started on a retry.
    failed_projects: BTreeSet<PathBuf>,
    /// Projects whose server was started.
    launched: BTreeSet<PathBuf>,
    /// The importers of JDT LS turned on for each started project (Maven, Gradle).
    imports: std::collections::BTreeMap<PathBuf, (bool, bool)>,
}

#[derive(Debug, Clone)]
pub struct JdtPlugin {
    state: Arc<PluginMutex<State>>,
    data: Option<PathBuf>,
    cache: Option<PathBuf>,
}

impl Default for JdtPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl JdtPlugin {
    pub fn new() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        Self::with_dirs(var("DEVFORGE_PLUGIN_DATA"), var("DEVFORGE_PLUGIN_CACHE"))
    }

    /// The plugin keeping its workspaces in `data`.
    pub fn with_data(data: Option<PathBuf>) -> Self {
        Self::with_dirs(data, None)
    }

    /// The plugin keeping its data in `data` and its workspaces in `cache`.
    pub fn with_dirs(data: Option<PathBuf>, cache: Option<PathBuf>) -> Self {
        Self {
            state: Arc::default(),
            data,
            cache,
        }
    }

    fn lock(&self) -> PluginMutexGuard<'_, State> {
        self.state.lock()
    }

    /// The model of the project at `root`, as JDT LS gets it; none when the IDE has none.
    fn model(host: &Host, root: &Path) -> Model {
        let mut model = match host.request("workspace/get", json!({ "project": root })) {
            Ok(info) => Model::read(root, &info["project"]),
            Err(error) => {
                log(&error);
                Model::default()
            }
        };
        match Self::jdks(host, root) {
            Ok((jdks, chosen)) => model.runtimes = settings::runtimes(&jdks, chosen.as_deref()),
            Err(error) => log(&error),
        }
        model
    }

    /// The JDKs on this machine, and the one the project at `root` gets: the one it was given,
    /// else the default.
    fn jdks(host: &Host, root: &Path) -> Result<(Vec<settings::Jdk>, Option<PathBuf>)> {
        let call = |method: &str, args: Value| {
            host.call_service(TOOLCHAINS, method, args, TOOLCHAINS_TIMEOUT)
        };
        // Asked first: it waits for a project that just opened, whose check finds the JDKs.
        let bound = call("bound", json!({ "project": root, "kind": "jdk" }))?;
        let listed = call("list", json!({ "kind": "jdk" }))?;
        let entries: Vec<&Value> = listed
            .as_array()
            .into_iter()
            .flatten()
            .filter(|entry| entry["missing"] != json!(true))
            .collect();
        let home = |value: &Value| value["home"].as_str().map(PathBuf::from);
        let jdks = entries
            .iter()
            .filter_map(|entry| {
                Some(settings::Jdk {
                    home: home(entry)?,
                    version: entry["version"].as_str()?.to_string(),
                })
            })
            .collect();
        let chosen = home(&bound).or_else(|| {
            entries
                .iter()
                .find(|entry| entry["default"] == json!(true))
                .and_then(|entry| home(entry))
        });
        Ok((jdks, chosen))
    }

    /// Answers `launch` for the project at `root`.
    fn launch(&self, host: &Host, root: &Path) -> Result<Value> {
        let data = self.data.clone().ok_or_else(|| Error::new("jdt.no-data"))?;
        let wanted = bundles_wanted(host);
        let prepared = {
            let mut state = self.lock();
            // A plugin came or went with its bundle: prepared again.
            let stale = |prepared: &Prepared| {
                wanted.as_ref().is_some_and(|wanted| {
                    let had: Vec<(String, String)> = prepared
                        .bundles
                        .iter()
                        .map(|b| (b.plugin.clone(), b.resource.clone()))
                        .collect();
                    &had != wanted && !state.preparing
                })
            };
            if state.prepared.as_ref().is_some_and(stale) {
                state.prepared = None;
            }
            match state.prepared.clone() {
                Some(prepared) => prepared,
                None => {
                    if let Some(error) = state.failed.take() {
                        state.failed_projects.insert(root.to_path_buf());
                        return Err(error);
                    }
                    state.waiting.insert(root.to_path_buf());
                    if !state.preparing {
                        state.preparing = true;
                        let (this, host) = (self.clone(), host.clone());
                        let spawned = std::thread::Builder::new()
                            .name("jdt-prepare".into())
                            .spawn(move || this.prepare(&host));
                        if let Err(error) = spawned {
                            state.preparing = false;
                            return Err(Error::new("jdt.io").with("reason", error.to_string()));
                        }
                    }
                    return Ok(json!({ "waiting": true }));
                }
            }
        };
        let model = Self::model(host, root);
        let answer = launch(
            &prepared,
            &data,
            self.cache.as_deref(),
            root,
            &model.settings(),
        )?;
        let mut state = self.lock();
        state.launched.insert(root.to_path_buf());
        state.imports.insert(root.to_path_buf(), model.imports());
        drop(state);
        Ok(answer)
    }

    /// Downloads the server and has the runtime installed, then starts the waiting servers.
    fn prepare(&self, host: &Host) {
        let outcome = host
            .start_retryable_task(TASK, "task.prepare", json!({}), true)
            .and_then(|task| match self.fetch(host, &task) {
                Ok(prepared) => {
                    let _ = task.succeed();
                    Ok(prepared)
                }
                Err(error) => {
                    let _ = task.fail(&error);
                    Err(error)
                }
            });
        let waiting = {
            let mut state = self.lock();
            state.preparing = false;
            let waiting = std::mem::take(&mut state.waiting);
            match outcome {
                Ok(prepared) => state.prepared = Some(prepared),
                Err(error) => {
                    state.failed = Some(error);
                    state.failed_projects.extend(waiting.iter().cloned());
                }
            }
            waiting
        };
        // Each asks `launch` again, which now answers how to start it or why it cannot.
        for project in waiting {
            let started = host.request(
                "language/start",
                json!({ "project": project, "server": SERVER }),
            );
            if let Err(error) = started {
                log(&error);
            }
        }
    }

    fn fetch(&self, host: &Host, task: &devforge_process_sdk::Task) -> Result<Prepared> {
        task.progress(None, Some("task.prepare.server"))?;
        // The server and what other plugins add to it are asked about together.
        let mut components = vec![json!({
            "resource": RESOURCE, "name": "Eclipse JDT LS", "why": "download.server",
        })];
        for (plugin, resource) in bundles_wanted(host).unwrap_or_default() {
            components.push(json!({
                "resource": resource, "onBehalfOf": plugin, "why": "download.bundle",
            }));
        }
        host.request_within(
            PREPARE_TIMEOUT,
            "net/allow",
            json!({ "components": components, "task": TASK }),
        )?;
        let resource = host.request_within(
            PREPARE_TIMEOUT,
            "resources/ensure",
            json!({ "id": RESOURCE, "task": TASK }),
        )?;
        let server = resource["path"]
            .as_str()
            .map(PathBuf::from)
            .ok_or_else(|| Error::new("jdt.server-broken").with("dir", ""))?;
        launch::launcher(&server)?;
        let version = resource["version"].as_str().unwrap_or_default().to_string();
        task.progress(None, Some("task.prepare.runtime"))?;
        let project = self.lock().waiting.iter().next().cloned();
        let asked = json!({ "key": TASK, "project": project });
        let runtime = host.call_service(RUNTIME, "get", asked, PREPARE_TIMEOUT)?;
        let java = runtime["java"]
            .as_str()
            .map(PathBuf::from)
            .filter(|java| java.is_file())
            .ok_or_else(|| Error::new("jdt.runtime-invalid"))?;
        launch::check_runtime(runtime["version"].as_str().unwrap_or_default())?;
        let bundles = Self::bundles(host);
        Ok(Prepared {
            server,
            version,
            java,
            bundles,
        })
    }

    /// The jars of the plugins contributing bundles, downloaded on their behalf if need be.
    fn bundles(host: &Host) -> Vec<Bundle> {
        let wanted = bundles_wanted(host).unwrap_or_default();
        let mut found = Vec::new();
        for (plugin, resource) in wanted {
            let ensured = host.request_within(
                PREPARE_TIMEOUT,
                "resources/ensure",
                json!({ "id": resource, "task": TASK, "onBehalfOf": plugin }),
            );
            match ensured {
                Ok(answer) => match answer["path"].as_str() {
                    Some(path) => found.push(Bundle {
                        plugin,
                        resource,
                        path: PathBuf::from(path),
                    }),
                    None => log(&Error::new("jdt.bundle-invalid").with("plugin", plugin)),
                },
                Err(error) => log(&error),
            }
        }
        found
    }

    /// Answers `execute` (`{project, command, arguments?}`) through `reply`. Starting the
    /// server may ask this plugin's `launch` meanwhile, which another thread answers.
    fn execute(host: &Host, args: &Value, reply: Reply) {
        let Some(project) = args["project"].as_str() else {
            reply.send(Err(
                Error::new("plugin.params.invalid").with("reason", "project")
            ));
            return;
        };
        let Some(command) = args["command"].as_str() else {
            reply.send(Err(
                Error::new("plugin.params.invalid").with("reason", "command")
            ));
            return;
        };
        let params = json!({
            "project": project,
            "server": SERVER,
            "command": command,
            "arguments": args.get("arguments").cloned().unwrap_or_else(|| json!([])),
        });
        reply.send(host.request_within(EXECUTE_TIMEOUT, "language/execute", params));
    }

    /// The user retried the failed preparation: it runs again, and the servers that could not
    /// start are started once it succeeds.
    fn retry(&self, host: &Host) {
        let mut state = self.lock();
        if state.preparing || state.prepared.is_some() {
            return;
        }
        state.failed = None;
        let failed = std::mem::take(&mut state.failed_projects);
        state.waiting.extend(failed);
        state.preparing = true;
        let (this, host) = (self.clone(), host.clone());
        let spawned = std::thread::Builder::new()
            .name("jdt-prepare".into())
            .spawn(move || this.prepare(&host));
        if let Err(error) = spawned {
            state.preparing = false;
            log(&Error::new("jdt.io").with("reason", error.to_string()));
        }
    }

    /// The model of `root` changed: its running server gets it.
    fn workspace_changed(&self, host: &Host, root: PathBuf) {
        if !self.lock().launched.contains(&root) {
            return;
        }
        let model = Self::model(host, &root);
        let configured = host.request(
            "language/configure",
            json!({ "project": root, "server": SERVER, "settings": model.settings() }),
        );
        if let Err(error) = configured {
            log(&error);
            return;
        }
        // An importer of JDT LS turned on or off reads the project again only when asked.
        let changed =
            self.lock().imports.insert(root.clone(), model.imports()) != Some(model.imports());
        if changed {
            let imported = host.request_within(
                EXECUTE_TIMEOUT,
                "language/execute",
                json!({ "project": root, "server": SERVER, "command": "java.project.import" }),
            );
            if let Err(error) = imported {
                log(&error);
            }
        }
    }
}

/// The bundles contributed now, as `(plugin, resource)`; `None` when the IDE does not say.
fn bundles_wanted(host: &Host) -> Option<Vec<(String, String)>> {
    match host.extensions(BUNDLES_POINT) {
        Ok(contributions) => Some(
            contributions
                .into_iter()
                .filter_map(|c| {
                    let resource = c.data["resource"].as_str()?.to_string();
                    Some((c.plugin, resource))
                })
                .collect(),
        ),
        Err(error) => {
            log(&error);
            None
        }
    }
}

/// Writes `error` to the plugin's log (its standard error, which the IDE keeps).
fn log(error: &Error) {
    eprintln!("devforge-java-jdt: {}: {error}", error.code());
}

impl Plugin for JdtPlugin {
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if implementation == classfile::IMPLEMENTATION && method == "read" {
            return classfile::read(host.host(), &args);
        }
        if implementation == LIBRARIES && method == "locate" {
            let found = args["uri"].as_str().and_then(located::class);
            return Ok(found.unwrap_or_default());
        }
        if implementation == LIBRARIES && method == "libraries" {
            let root = Path::new(args["project"].as_str().unwrap_or_default());
            let (jdks, chosen) = Self::jdks(host, root)?;
            // The one of the project, else any: what is in the JDK is much the same.
            let used = jdks.iter().find(|jdk| Some(&jdk.home) == chosen.as_ref());
            let used = used.or_else(|| jdks.first());
            let shown = used.map(|jdk| located::jdk(&jdk.home, &format!("JDK {}", jdk.version)));
            return Ok(json!({ "libraries": shown.into_iter().collect::<Vec<_>>() }));
        }
        if implementation != IMPLEMENTATION || method != launch::LAUNCH {
            return Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method));
        }
        let root = args["project"]
            .as_str()
            .map(PathBuf::from)
            .ok_or_else(|| Error::new("plugin.params.invalid").with("reason", "project"))?;
        self.launch(host, &root)
    }

    fn call_service(&self, host: &Cx, call: ServiceCall, reply: Reply) {
        if call.implementation == COMMANDS_IMPLEMENTATION && call.method == "execute" {
            Self::execute(host, &call.args, reply);
        } else {
            reply.send(Err(Error::new("plugin.service.unsupported")
                .with("implementation", call.implementation)
                .with("method", call.method)));
        }
    }

    fn event(&self, host: &Cx, topic: &str, event: Value) {
        if topic == devforge_process_sdk::SERVICE_NOTE && event["data"]["kind"] == "jdk" {
            host.libraries_changed(event["data"]["project"].as_str());
        }
        if topic == devforge_process_sdk::TASK_RETRY && event["key"] == TASK {
            self.retry(host);
        } else if topic == WORKSPACE_CHANGED
            && let Some(project) = event["project"].as_str()
        {
            self.workspace_changed(host, PathBuf::from(project));
        } else if topic == devforge_process_sdk::SERVICE_NOTE && host.task_note(&event) {
            // What the runtime waits for, in the task's log.
        } else if topic == devforge_process_sdk::SERVICE_NOTE
            && event["data"]["kind"] == "jdk"
            && let Some(project) = event["data"]["project"].as_str()
        {
            // The toolchains plugin: the project uses another JDK.
            self.workspace_changed(host, PathBuf::from(project));
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
