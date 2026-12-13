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

pub mod catalog;
pub mod detect;
pub mod full;
pub mod import;
pub mod jdk;
pub mod requirements;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_base::{Error, Result};
use devforge_process_sdk::roots::Nested;
use devforge_process_sdk::{
    Cx, Host, Plugin, PluginMutex, SERVICE_NOTE, SETTINGS_CHANGED, Serial, TASK_CANCELLED, Turn,
};
use serde_json::{Value, json};

use crate::catalog::{Cache, Query};
use crate::detect::{Places, detect};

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
    fn gradle_for(&self, root: &Path) -> Result<(Option<PathBuf>, String)> {
        if let Some(version) = jdk::wrapper_version(root) {
            return Ok((None, version));
        }
        let places = self.places.clone().unwrap_or_else(Places::current);
        detect(&places)
            .into_iter()
            .next()
            .map(|found| (Some(found.home), found.version))
            .ok_or_else(|| Error::new("gradle.not-installed"))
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
            models.push(self.import_build(host, project, root)?);
        }
        Ok(match models.len() {
            1 => models.swap_remove(0),
            _ => import::merge_models(&models),
        })
    }

    /// The model of the build at `build` in `project`: the last answer, else one module; asks
    /// Gradle again in the background when that answer is missing or out of date.
    fn import_build(&self, host: &Host, project: &Path, build: &Path) -> Result<Value> {
        let data = env_dir("DEVFORGE_PLUGIN_DATA");
        let known = self.answer(build, data.as_deref());
        let (gradle_home, version) = self.gradle_for(build)?;
        let java_home = if jdk::named_by_build(build) {
            None
        } else {
            let found: Vec<(PathBuf, u32)> = jdk::candidates()
                .into_iter()
                .filter_map(|home| Some((home.clone(), jdk::java_version(&home)?)))
                .collect();
            Some(jdk::choose(&version, &found)?)
        };
        let with = format!("{gradle_home:?}|{version}|{java_home:?}");
        let fingerprint = full::fingerprint(&import::build_files(build), &with);
        let current = known.as_ref().is_some_and(|(made, _)| *made == fingerprint);
        if !current && let Some(dir) = env_dir("DEVFORGE_PLUGIN_DIR") {
            let job = Job {
                project: project.to_path_buf(),
                build: build.to_path_buf(),
                fingerprint,
                params: full::request(build, gradle_home.as_deref(), java_home.as_deref()),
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
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&self, host: &Cx, topic: &str, event: Value) {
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

/// Runs `job` on a thread of its own as a cancellable task, unless one runs for its build: asks
/// the sidecar, keeps the answer and has the IDE import the build again.
fn start(host: &Host, imports: &Arc<Imports>, job: Job) {
    let Some(turn) = imports.running.try_claim(job.build.clone()) else {
        return;
    };
    let (worker, shared) = (host.clone(), Arc::clone(imports));
    // A thread that did not start dropped the turn with it.
    let _ = std::thread::Builder::new()
        .name("gradle-import".into())
        .spawn(move || run(&worker, &shared, &job, turn));
}

fn run(host: &Host, imports: &Imports, job: &Job, _turn: Turn<PathBuf>) {
    let key = format!("{}{}", full::TASK_PREFIX, job.build.display());
    let name = job
        .build
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let Ok(task) = host.start_task(&key, "task.import", json!({ "project": name }), true) else {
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
