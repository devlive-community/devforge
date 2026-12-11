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

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, SERVICE_NOTE, SerialPlugin, TASK_CANCELLED};
use serde_json::{Value, json};

use crate::catalog::{Cache, Query};
use crate::detect::{Places, detect};

/// The imports: running, and the last answers by build with their fingerprints.
#[derive(Debug, Default)]
struct Imports {
    running: Mutex<BTreeSet<PathBuf>>,
    answers: Mutex<HashMap<PathBuf, (String, Value)>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// The Gradle plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct GradlePlugin {
    /// Where to look; this machine's unless a test says otherwise.
    places: Option<Places>,
    catalog: Cache,
    imports: Arc<Imports>,
}

/// One import to run.
struct Job {
    project: PathBuf,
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

    /// The model of the build at `project`: the last answer, else one module; asks Gradle again
    /// in the background when that answer is missing or out of date.
    fn import(&self, host: &Host, project: &Path) -> Result<Value> {
        if !import::is_build(project) {
            return Err(
                Error::new("gradle.build-missing").with("dir", project.display().to_string())
            );
        }
        let data = env_dir("DEVFORGE_PLUGIN_DATA");
        let known = self.answer(project, data.as_deref());
        let (gradle_home, version) = self.gradle_for(project)?;
        let java_home = if jdk::named_by_build(project) {
            None
        } else {
            let found: Vec<(PathBuf, u32)> = jdk::candidates()
                .into_iter()
                .filter_map(|home| Some((home.clone(), jdk::java_version(&home)?)))
                .collect();
            Some(jdk::choose(&version, &found)?)
        };
        let with = format!("{gradle_home:?}|{version}|{java_home:?}");
        let fingerprint = full::fingerprint(&import::build_files(project), &with);
        let current = known.as_ref().is_some_and(|(made, _)| *made == fingerprint);
        if !current && let Some(dir) = env_dir("DEVFORGE_PLUGIN_DIR") {
            let job = Job {
                project: project.to_path_buf(),
                fingerprint,
                params: full::request(project, gradle_home.as_deref(), java_home.as_deref()),
                classpath: full::classpath(&dir),
                data,
            };
            start(host, &self.imports, job);
        }
        // Until Gradle answers again, the last answer is closer than none.
        Ok(match known {
            Some((_, answer)) => import::model(&answer),
            None => import::fallback(project),
        })
    }

    /// The last answer for `project` and its fingerprint: remembered, else kept on disk.
    fn answer(&self, project: &Path, data: Option<&Path>) -> Option<(String, Value)> {
        // Its own statement: the guard must be gone before the lock is taken again.
        let remembered = lock(&self.imports.answers).get(project).cloned();
        remembered.or_else(|| {
            let kept = full::load(data?, project)?;
            lock(&self.imports.answers).insert(project.to_path_buf(), kept.clone());
            Some(kept)
        })
    }

    fn releases(&mut self, host: &Host) -> Result<Vec<catalog::Release>> {
        let text = self
            .catalog
            .get(catalog::VERSIONS_URL, |url| fetch_list(host, url))?;
        catalog::parse_releases(&text)
    }
}

impl SerialPlugin for GradlePlugin {
    fn call_extension(
        &mut self,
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

    fn event(&mut self, host: &Cx, topic: &str, event: Value) {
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
        let (host, key) = (host.host().clone(), key.to_string());
        // Asking the IDE waits for its answer: not on the worker.
        let _ = std::thread::Builder::new()
            .name("gradle-cancel".into())
            .spawn(move || {
                let args = json!({ "key": key });
                let timeout = std::time::Duration::from_secs(10);
                if let Err(error) = host.call_service(full::INTERFACE, "cancel", args, timeout) {
                    eprintln!("gradle: the import could not be cancelled: {error}");
                }
            });
    }
}

/// Runs `job` on a thread of its own as a cancellable task, unless one runs for its build: asks
/// the sidecar, keeps the answer and has the IDE import the build again.
fn start(host: &Host, imports: &Arc<Imports>, job: Job) {
    if !lock(&imports.running).insert(job.project.clone()) {
        return;
    }
    let (worker, shared) = (host.clone(), Arc::clone(imports));
    let project = job.project.clone();
    let spawned = std::thread::Builder::new()
        .name("gradle-import".into())
        .spawn(move || {
            run(&worker, &shared, &job);
            lock(&shared.running).remove(&job.project);
        });
    if spawned.is_err() {
        lock(&imports.running).remove(&project);
    }
}

fn run(host: &Host, imports: &Imports, job: &Job) {
    let key = format!("{}{}", full::TASK_PREFIX, job.project.display());
    let name = job
        .project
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
        && let Err(error) = full::save(data, &job.project, &job.fingerprint, &answer)
    {
        let _ = task.log("warn", &error.to_string());
    }
    lock(&imports.answers).insert(job.project.clone(), (job.fingerprint.clone(), answer));
    let _ = task.succeed();
    if let Err(error) = host.request("workspace/reimport", json!({ "project": job.project })) {
        eprintln!("gradle: the build could not be imported again: {error}");
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
