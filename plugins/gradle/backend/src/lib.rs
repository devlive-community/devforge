//! The Gradle plugin's code: the Gradle provider of the toolchains plugin, which finds the
//! Gradle distributions installed on this machine (see [`detect`]), those that can be
//! downloaded (see [`catalog`]) and the version a project asks for (see [`requirements`]).
//!
//! It contributes the extension `gradle` (implementation `gradle`) to the toolchains plugin's
//! point `org.devlive.devforge.toolchains.provider`. The toolchains plugin calls:
//!
//! - `detect` → `{toolchains: [..]}` in the toolchains plugin's shape;
//! - `remoteOptions` → `{vendors: [{id, name}], versions: [{major, earlyAccess}]}`;
//! - `listRemote` (a [`catalog::Query`]) → `{packages: [..]}`;
//! - `resolve` (`{id}`) → where the release is downloaded from and its SHA-256;
//! - `verify` (`{dir}`) → `{toolchain}`: the Gradle unpacked in `dir`;
//! - `requirements` (`{project}`) → `{requirements: [..]}`, strongest first.
//!
//! It also imports Gradle builds: the extension `gradle` (implementation `gradle-import`) of
//! the platform's point `org.devlive.devforge.platform.projectImporter` answers `import`
//! (`{project}`) with the last model Gradle gave for the build (see [`import`]), or one module
//! with the conventional folders before it gave any; when the build files, the Gradle or the
//! JDK changed, it asks Gradle again in the background, as a task that can be cancelled, on the
//! JVM Bridge plugin's sidecar (see [`full`], [`jdk`]), and has the IDE import the build again
//! once it answered.
//!
//! Gradle runs on the project's JDK when it can, else on the newest JDK here it runs on, of
//! those this machine has and those the toolchains plugin knows. A build with no Gradle to run
//! it, no JDK Gradle runs on, or an `org.gradle.java.home` Gradle cannot use keeps the model it
//! had, and the windows showing its project say why (see [`notices`]).
//!
//! Its tool window (`ui/gradle/index.js`) calls the plugin's code (see [`window`]):
//!
//! - `view` → the window's project as [`window::view`] shows it;
//! - `reimport` → asks Gradle about the project's builds again, even if nothing changed;
//! - `setOffline` (`{offline}`) → keeps the user's choice for the project and imports it again
//!   with it;
//! - `runTask` (`{build, task}`) → runs the task (its Gradle path) of that build (see
//!   [`task`]) with the window's offline switch, as a run of the window that is not saved.
//!
//! The window hears [`window::CHANGED`] (`{project}`) when an import starts or ends.
//!
//! Its run configuration type `task` (implementation `task`) runs Gradle tasks: the platform
//! asks `launch` (`{project, configuration}`) for the command (see [`task`]).

pub mod catalog;
pub mod declared;
pub mod detect;
pub mod full;
pub mod import;
pub mod jdk;
pub mod notices;
pub mod requirements;
pub mod task;
pub mod window;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_base::{Error, Result};
use devforge_process_sdk::roots::Nested;
use devforge_process_sdk::{
    Cx, Host, NOTICE_ACTION, NOTICE_DISMISSED, PROJECT_OPENED, Plugin, PluginMutex, Reply,
    SERVICE_NOTE, SETTINGS_CHANGED, Serial, ServiceCall, TASK_CANCELLED, Turn, UiCaller,
};
use serde_json::{Value, json};

use crate::catalog::{Cache, Query};
use crate::detect::{Places, detect};
use crate::jdk::Problem;
use crate::notices::{Change, Notices};

/// The toolchains plugin's registry, for the JDKs it knows and the one a project has.
pub const TOOLCHAINS: &str = "devforge:toolchains/registry@1.0.0";
/// The service that knows artifacts and their versions.
const ARTIFACTS: &str = "devforge:jvm-repository/artifacts@1.0.0";
/// How long Central may take to say which versions there are.
const UPDATES_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3 * 60);
const TOOLCHAINS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The imports: running, and the last answers by build with their fingerprints.
#[derive(Debug, Default)]
struct Imports {
    running: Serial<PathBuf>,
    answers: PluginMutex<HashMap<PathBuf, (String, Value)>>,
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// The Gradle plugin as the IDE runs it; calls run at the same time.
#[derive(Debug, Default)]
pub struct GradlePlugin {
    /// Where to look; this machine's unless a test says otherwise.
    places: Option<Places>,
    catalog: PluginMutex<Cache>,
    imports: Arc<Imports>,
    /// How builds below an opened project are looked for, as last read from the settings.
    nested: PluginMutex<Nested>,
    /// The projects imported so far, imported again when where the builds are may change.
    projects: PluginMutex<std::collections::BTreeSet<PathBuf>>,
    /// What the windows are told about builds that cannot be imported.
    notices: PluginMutex<Notices>,
    /// The tool window's choices being changed, one project at a time.
    choosing: Serial<PathBuf>,
}

/// The plugin's settings section.
const SECTION: &str = "gradle";

/// One import to run.
struct Job {
    /// The opened project, imported again once Gradle answers.
    project: PathBuf,
    /// The build's folder: the project, or a folder below it.
    build: PathBuf,
    fingerprint: String,
    params: Value,
    classpath: Vec<String>,
    data: Option<PathBuf>,
}

#[derive(Debug, serde::Deserialize)]
struct DirArgs {
    dir: std::path::PathBuf,
}

#[derive(Debug, serde::Deserialize)]
struct ProjectArgs {
    project: std::path::PathBuf,
}

#[derive(Debug, serde::Deserialize)]
struct OfflineArgs {
    offline: bool,
}

#[derive(Debug, serde::Deserialize)]
struct TaskArgs {
    build: PathBuf,
    task: String,
}

#[derive(Debug, serde::Deserialize)]
struct IdArgs {
    id: String,
}

fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

/// The release list, read through the IDE.
fn fetch_list(host: &Host, url: &str) -> Result<String> {
    let read = host.fetch(url, None)?;
    if read.status != 200 {
        return Err(
            Error::new("gradle.catalog-unreachable").with("status", read.status.to_string())
        );
    }
    Ok(read.text)
}

impl GradlePlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// The plugin looking for Gradle in `places`.
    pub fn with_places(places: Places) -> Self {
        Self {
            places: Some(places),
            ..Self::default()
        }
    }

    /// The Gradle that runs the build at `root` (`None`: its wrapper) and its version.
    fn gradle_for(&self, root: &Path) -> std::result::Result<(Option<PathBuf>, String), Problem> {
        if let Some(version) = jdk::wrapper_version(root) {
            return Ok((None, version));
        }
        let places = self.places.clone().unwrap_or_else(Places::current);
        detect(&places)
            .into_iter()
            .next()
            .map(|found| (Some(found.home), found.version))
            .ok_or(Problem::NoGradle)
    }

    /// The Gradle and the JDK for the build at `build` of `project`.
    fn runner_for(
        &self,
        host: &Host,
        project: &Path,
        build: &Path,
    ) -> std::result::Result<(Option<PathBuf>, String, Option<PathBuf>), Problem> {
        let (gradle_home, version) = self.gradle_for(build)?;
        let (known, preferred) = toolchain_jdks(host, project);
        let candidates = jdk::with_versions(jdk::candidates(), known);
        let java_home = jdk::java_for(build, &version, &candidates, preferred.as_deref())?;
        Ok((gradle_home, version, java_home))
    }

    /// Shows or takes away notices in the windows.
    fn apply(host: &Host, changes: Vec<Change>) {
        for change in changes {
            let _ = match change {
                Change::Show { window, notice } => host.notice(&window, notice),
                Change::Clear { window, id } => host.clear_notice(&window, &id),
            };
        }
    }

    /// How builds below an opened project are looked for, read from the settings (the last
    /// known way when they cannot be read).
    fn read_nested(&self, host: &Host) -> Nested {
        let keys = Nested::keys(SECTION);
        let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
        match host.settings(&keys) {
            Ok(values) => {
                let nested = Nested::from_settings(SECTION, &values);
                *self.nested.lock() = nested;
                nested
            }
            Err(_) => *self.nested.lock(),
        }
    }

    /// The model of the builds of `project`: the project itself, or those in folders below it
    /// (see [`import::build_roots`]), merged; nothing when there are none.
    fn import(&self, host: &Host, project: &Path) -> Result<Value> {
        self.projects.lock().insert(project.to_path_buf());
        let roots = import::build_roots(project, self.read_nested(host));
        let mut models = Vec::with_capacity(roots.len());
        for root in &roots {
            models.push(self.import_build(host, project, root, false)?);
        }
        Ok(match models.len() {
            1 => models.swap_remove(0),
            _ => import::merge_models(&models),
        })
    }

    /// The model of the build at `build` in `project`: the last answer, else one module; asks
    /// Gradle again in the background when that answer is missing or out of date, or `again`.
    fn import_build(
        &self,
        host: &Host,
        project: &Path,
        build: &Path,
        again: bool,
    ) -> Result<Value> {
        let data = env_dir("DEVFORGE_PLUGIN_DATA");
        let options = data
            .as_deref()
            .map(|data| window::load_options(data, project))
            .unwrap_or_default();
        let known = self.answer(build, data.as_deref());
        let runner = self.runner_for(host, project, build);
        let changes = self
            .notices
            .lock()
            .report(project, build, runner.as_ref().err());
        Self::apply(host, changes);
        let Ok((gradle_home, version, java_home)) = runner else {
            // Gradle cannot be asked: the last answer, which the notice says is not current.
            return Ok(match known {
                Some((_, answer)) => import::model(&answer),
                None => import::fallback(build),
            });
        };
        let with = format!(
            "{}|{gradle_home:?}|{version}|{java_home:?}|{}",
            full::FORMAT,
            options.fingerprint()
        );
        let fingerprint = full::fingerprint(&import::build_files(build), &with);
        let current = known.as_ref().is_some_and(|(made, _)| *made == fingerprint);
        if (again || !current)
            && let Some(dir) = env_dir("DEVFORGE_PLUGIN_DIR")
        {
            let mut params = full::request(build, gradle_home.as_deref(), java_home.as_deref());
            if options.offline {
                params["offline"] = json!(true);
            }
            let job = Job {
                project: project.to_path_buf(),
                build: build.to_path_buf(),
                fingerprint,
                params,
                classpath: full::classpath(&dir),
                data,
            };
            start(host, &self.imports, job);
        }
        // Until Gradle answers again, the last answer is closer than none.
        Ok(match known {
            Some((_, answer)) => import::model(&answer),
            None => import::fallback(build),
        })
    }

    /// The last answer for `project` and its fingerprint: remembered, else kept on disk.
    fn answer(&self, project: &Path, data: Option<&Path>) -> Option<(String, Value)> {
        // Its own statement: the guard must be gone before the lock is taken again.
        let remembered = self.imports.answers.lock().get(project).cloned();
        remembered.or_else(|| {
            let kept = full::load(data?, project)?;
            self.imports
                .answers
                .lock()
                .insert(project.to_path_buf(), kept.clone());
            Some(kept)
        })
    }

    /// Asks Gradle about every build of `project` whose answer is out of date, or all of them
    /// when `again`.
    fn refresh(&self, host: &Host, project: &Path, again: bool) -> Result<()> {
        self.projects.lock().insert(project.to_path_buf());
        for build in import::build_roots(project, self.read_nested(host)) {
            self.import_build(host, project, &build, again)?;
        }
        Ok(())
    }

    /// What the tool window shows of `project`.
    fn view(&self, host: &Host, project: &Path) -> Value {
        let data = env_dir("DEVFORGE_PLUGIN_DATA");
        let options = data
            .as_deref()
            .map(|data| window::load_options(data, project))
            .unwrap_or_default();
        let roots = import::build_roots(project, self.read_nested(host));
        let importing = roots
            .iter()
            .any(|build| self.imports.running.is_busy(build));
        let builds: Vec<(PathBuf, Option<Value>)> = roots
            .into_iter()
            .map(|build| {
                let answer = self.answer(&build, data.as_deref()).map(|(_, a)| a);
                (build, answer)
            })
            .collect();
        window::view(project, &builds, &options, importing)
    }

    /// Keeps the tool window's offline switch for `project`, then imports it with it.
    fn set_offline(&self, host: &Host, project: &Path, offline: bool) -> Result<Value> {
        let data = env_dir("DEVFORGE_PLUGIN_DATA").ok_or_else(|| Error::new("gradle.no-data"))?;
        self.choosing.run(project.to_path_buf(), || {
            let mut options = window::load_options(&data, project);
            options.offline = offline;
            window::save_options(&data, project, &options)
        })?;
        self.refresh(host, project, false)?;
        changed(host, project);
        Ok(Value::Null)
    }

    /// Runs the task `args.task` of the build at `args.build` in `window`.
    fn run_task(&self, host: &Host, window: &str, project: &Path, args: TaskArgs) -> Result<Value> {
        if !args.build.starts_with(project) {
            return Err(
                Error::new("gradle.build-unknown").with("build", args.build.display().to_string())
            );
        }
        let offline = env_dir("DEVFORGE_PLUGIN_DATA")
            .map(|data| window::load_options(&data, project).offline)
            .unwrap_or_default();
        let configuration = task::from_window(project, &args.build, args.task.trim(), offline);
        host.request(
            "run/start",
            json!({ "window": window, "configuration": configuration }),
        )
    }

    /// How to run a task configuration.
    fn launch_task(&self, host: &Host, args: Value) -> Result<Value> {
        let task::LaunchArgs {
            project,
            configuration,
        } = parse(args)?;
        self.answer_task(host, &project, &configuration.options)
    }

    /// Fails when there is no Gradle, or no JDK it runs on, to run a configuration with.
    fn has_sdk(&self, host: &Host, args: Value) -> Result<Value> {
        self.launch_task(host, args.clone())?;
        let args: task::LaunchArgs = parse(args)?;
        let options = &args.configuration.options;
        if !options.jdk.trim().is_empty() {
            return Ok(Value::Null);
        }
        let folder = task::working_folder(&args.project, options, self.read_nested(host));
        let build = task::wrapper(&args.project, &folder)
            .and_then(|script| script.parent().map(Path::to_path_buf))
            .unwrap_or(folder);
        match self.runner_for(host, &args.project, &build) {
            Err(Problem::NoJdk { gradle, min, max }) => Err(Error::new("gradle.no-jdk")
                .with("gradle", gradle)
                .with("min", min)
                .with("max", max)
                .with("sdk", "jdk")),
            _ => Ok(Value::Null),
        }
    }

    /// How to compile a module before it runs; null for one Gradle does not know.
    fn build(&self, host: &Host, args: &Value) -> Result<Value> {
        let project = PathBuf::from(args["project"].as_str().unwrap_or_default());
        let gradle = &args["module"]["properties"]["gradle"];
        let (Some(path), Some(dir)) = (gradle["path"].as_str(), gradle["dir"].as_str()) else {
            return Ok(Value::Null);
        };
        let roots = import::build_roots(&project, self.read_nested(host));
        let options = task::build(&roots, path, Path::new(dir), args["tests"] == true);
        self.answer_task(host, &project, &options)
    }

    /// How to build, rebuild or clean the whole project: each of its Gradle builds.
    fn make(&self, host: &Host, args: &Value) -> Result<Value> {
        let project = PathBuf::from(args["project"].as_str().unwrap_or_default());
        let action = args["action"].as_str().unwrap_or_default();
        let offline = env_dir("DEVFORGE_PLUGIN_DATA")
            .map(|data| window::load_options(&data, &project).offline)
            .unwrap_or_default();
        let steps = import::build_roots(&project, self.read_nested(host))
            .iter()
            .filter_map(|root| task::make(root, action, offline))
            .map(|options| self.answer_task(host, &project, &options))
            .collect::<Result<Vec<Value>>>()?;
        Ok(json!({ "steps": steps }))
    }

    fn answer_task(&self, host: &Host, project: &Path, options: &task::Options) -> Result<Value> {
        let folder = task::working_folder(project, options, self.read_nested(host));
        let places = self.places.clone().unwrap_or_else(Places::current);
        let gradle = task::gradle(project, &folder, options, || {
            detect(&places)
                .into_iter()
                .find_map(|found| found.executables.get("gradle").cloned())
        })?;
        // The JDK the build is imported with, from the build whose wrapper runs.
        let build = task::wrapper(project, &folder)
            .and_then(|script| script.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| folder.clone());
        let java_home = if options.jdk.trim().is_empty() {
            self.runner_for(host, project, &build)
                .ok()
                .and_then(|(_, _, java)| java)
        } else {
            None
        };
        task::answer(options, &gradle, &folder, java_home.as_deref())
    }

    fn releases(&self, host: &Host) -> Result<Vec<catalog::Release>> {
        // Its own statement: the lock must be gone before the IDE is asked.
        let kept = self.catalog.lock().fresh(catalog::VERSIONS_URL);
        let text = match kept {
            Some(text) => text,
            None => {
                let text = fetch_list(host, catalog::VERSIONS_URL)?;
                self.catalog.lock().keep(catalog::VERSIONS_URL, &text);
                text
            }
        };
        catalog::parse_releases(&text)
    }
}

impl GradlePlugin {
    /// The versions the project's build files name, each `{group, artifact, version, path,
    /// start, end}` with the bytes of the version in the file at `path`.
    fn declared(host: &Host, project: &Path) -> Vec<Value> {
        let texts: Vec<(PathBuf, String)> = declared::files(project)
            .into_iter()
            .filter_map(|path| {
                let open = host.editor_text(&path).ok().flatten();
                let text = open.or_else(|| std::fs::read_to_string(&path).ok())?;
                Some((path, text))
            })
            .collect();
        declared::versions(&texts)
            .into_iter()
            .map(|one| {
                json!({
                    "group": one.group, "artifact": one.artifact, "version": one.version,
                    "path": one.path, "start": one.place.start, "end": one.place.end,
                })
            })
            .collect()
    }

    /// The versions the project's build files name that Maven Central has a newer one for.
    fn updates(host: &Host, project: &Path) -> Result<Value> {
        let found = Self::declared(host, project);
        let args = json!({ "root": project, "declared": found });
        host.call_service(ARTIFACTS, "updates", args, UPDATES_TIMEOUT)
    }
}

/// The service that tells other plugins where the project writes down its versions.
const VERSIONS: &str = "versions";

impl Plugin for GradlePlugin {
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("gradle", "detect") => {
                let places = self.places.clone().unwrap_or_else(Places::current);
                Ok(json!({ "toolchains": detect(&places) }))
            }
            ("gradle", "remoteOptions") => {
                let releases = self.releases(host)?;
                Ok(json!({
                    "vendors": catalog::vendors(),
                    "versions": catalog::majors(&releases),
                }))
            }
            ("gradle", "listRemote") => {
                let query: Query = if args.is_null() {
                    Query::default()
                } else {
                    parse(args)?
                };
                let releases = self.releases(host)?;
                Ok(json!({ "packages": catalog::packages(&releases, &query) }))
            }
            ("gradle", "resolve") => {
                let IdArgs { id } = parse(args)?;
                let resolved = catalog::resolve(&self.releases(host)?, &id)?;
                serde_json::to_value(resolved)
                    .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
            }
            ("gradle", "requirements") => {
                let ProjectArgs { project } = parse(args)?;
                Ok(json!({ "requirements": requirements::read(&project) }))
            }
            ("gradle", "verify") => {
                let DirArgs { dir } = parse(args)?;
                Ok(json!({ "toolchain": detect::verify(&dir)? }))
            }
            ("gradle-import", "import") => {
                let ProjectArgs { project } = parse(args)?;
                self.import(host, &project)
            }
            (task::IMPLEMENTATION, "build") => self.build(host, &args),
            (task::IMPLEMENTATION, "make") => self.make(host, &args),
            (task::IMPLEMENTATION, "sdk") => self.has_sdk(host, args),
            (task::IMPLEMENTATION, "launch") => self.launch_task(host, args),
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn call_service(&self, cx: &Cx, call: ServiceCall, reply: Reply) {
        if (call.implementation.as_str(), call.method.as_str()) != (VERSIONS, "declared") {
            reply.send(Err(Error::new("plugin.service.unsupported")
                .with("implementation", call.implementation)
                .with("method", call.method)));
            return;
        }
        let declared =
            parse(call.args).map(|ProjectArgs { project }| Self::declared(cx.host(), &project));
        reply.send(declared.map(|declared| json!({ "declared": declared })));
    }

    fn ui_request(
        &self,
        host: &Cx,
        caller: &UiCaller,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        let project = caller
            .project
            .clone()
            .ok_or_else(|| Error::new("gradle.no-project"))?;
        match method {
            "view" => Ok(self.view(host, &project)),
            "reimport" => {
                self.refresh(host, &project, true)?;
                changed(host, &project);
                Ok(Value::Null)
            }
            "setOffline" => {
                let OfflineArgs { offline } = parse(params)?;
                self.set_offline(host, &project, offline)
            }
            "updates" => Self::updates(host, &project),
            "runTask" => self.run_task(host, &caller.window, &project, parse(params)?),
            _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
        }
    }

    fn event(&self, host: &Cx, topic: &str, event: Value) {
        let text = |key: &str| event.get(key).and_then(Value::as_str).unwrap_or_default();
        match topic {
            PROJECT_OPENED => {
                let changes = self
                    .notices
                    .lock()
                    .opened(text("window"), Path::new(text("project")));
                Self::apply(host.host(), changes);
                return;
            }
            NOTICE_DISMISSED => {
                self.notices.lock().dismissed(text("window"), text("id"));
                return;
            }
            NOTICE_ACTION => {
                let project = (text("action") == notices::RETRY)
                    .then(|| self.notices.lock().acted(text("id")))
                    .flatten();
                if let Some(project) = project
                    && let Err(error) = host
                        .host()
                        .request("workspace/reimport", json!({ "project": project }))
                {
                    eprintln!("gradle: the project could not be imported again: {error}");
                }
                return;
            }
            _ => {}
        }
        if topic == SETTINGS_CHANGED {
            // Where the builds are may have changed: the projects are imported again.
            let projects: Vec<PathBuf> = self.projects.lock().iter().cloned().collect();
            for project in projects {
                if let Err(error) = host
                    .host()
                    .request("workspace/reimport", json!({ "project": project }))
                {
                    eprintln!("gradle: the project could not be imported again: {error}");
                }
            }
            return;
        }
        if topic == SERVICE_NOTE {
            // Gradle's output while it imports, for the import task's log.
            if let Some((key, level, text)) = full::log_line(&event) {
                let _ = host.notify(
                    "task/log",
                    json!({ "key": key, "level": level, "text": text }),
                );
            }
            return;
        }
        let Some(key) = event.get("key").and_then(Value::as_str) else {
            return;
        };
        if topic != TASK_CANCELLED || !key.starts_with(full::TASK_PREFIX) {
            return;
        }
        let args = json!({ "key": key });
        let timeout = std::time::Duration::from_secs(10);
        if let Err(error) = host.call_service(full::INTERFACE, "cancel", args, timeout) {
            eprintln!("gradle: the import could not be cancelled: {error}");
        }
    }
}

/// The JDKs the toolchains plugin knows, and the one `project` has; none when it cannot say.
fn toolchain_jdks(host: &Host, project: &Path) -> (Vec<PathBuf>, Option<PathBuf>) {
    let call =
        |method: &str, args: Value| host.call_service(TOOLCHAINS, method, args, TOOLCHAINS_TIMEOUT);
    let home = |value: &Value| value["home"].as_str().map(PathBuf::from);
    // Asked first: it waits for a project that just opened, whose check finds the JDKs.
    let bound = call("bound", json!({ "project": project, "kind": "jdk" }))
        .ok()
        .and_then(|bound| home(&bound));
    let known = call("list", json!({ "kind": "jdk" }))
        .ok()
        .and_then(|listed| listed.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry["missing"] != json!(true))
        .filter_map(home)
        .collect();
    (known, bound)
}

/// Runs `job` on a thread of its own as a cancellable task, unless one runs for its build: asks
/// the sidecar, keeps the answer and has the IDE import the build again.
fn start(host: &Host, imports: &Arc<Imports>, job: Job) {
    let Some(turn) = imports.running.try_claim(job.build.clone()) else {
        return;
    };
    let (worker, shared) = (host.clone(), Arc::clone(imports));
    let project = job.project.clone();
    let spawned = std::thread::Builder::new()
        .name("gradle-import".into())
        .spawn(move || run(&worker, &shared, &job, turn));
    // A thread that did not start dropped the turn with it.
    if spawned.is_ok() {
        changed(host, &project);
    }
}

/// Tells the tool window that what it shows of `project` may have changed.
fn changed(host: &Host, project: &Path) {
    let data = json!({ "project": project.display().to_string() });
    if let Err(error) = host.emit(None, window::CHANGED, data) {
        eprintln!("gradle: the tool window was not told of a change: {error}");
    }
}

fn run(host: &Host, imports: &Imports, job: &Job, turn: Turn<PathBuf>) {
    run_job(host, imports, job);
    // Its turn over first, so the window sees the import as over.
    drop(turn);
    changed(host, &job.project);
}

fn run_job(host: &Host, imports: &Imports, job: &Job) {
    let key = format!("{}{}", full::TASK_PREFIX, job.build.display());
    let name = job
        .build
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let Ok(task) = host.start_project_task(
        &job.build,
        &key,
        "task.import",
        json!({ "project": name }),
        true,
    ) else {
        return;
    };
    let args = json!({
        "purpose": full::PURPOSE,
        "classpath": job.classpath,
        "method": full::METHOD,
        "params": job.params,
        "timeoutMs": u64::try_from(full::TIMEOUT.as_millis()).unwrap_or(u64::MAX),
        "key": key,
    });
    let answer = match host
        .call_service(full::INTERFACE, "call", args, full::TIMEOUT)
        .map_err(full::failure)
    {
        Ok(answer) => answer,
        Err(error) => {
            let _ = task.fail(&error);
            return;
        }
    };
    if let Some(data) = &job.data
        && let Err(error) = full::save(data, &job.build, &job.fingerprint, &answer)
    {
        let _ = task.log("warn", &error.to_string());
    }
    imports
        .answers
        .lock()
        .insert(job.build.clone(), (job.fingerprint.clone(), answer));
    let _ = task.succeed();
    if let Err(error) = host.request("workspace/reimport", json!({ "project": job.project })) {
        eprintln!("gradle: the build could not be imported again: {error}");
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
