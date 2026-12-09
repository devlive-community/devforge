//! The Maven plugin's code: the Maven provider of the toolchains plugin, which finds the Maven
//! distributions installed on this machine (see [`detect`]), those that can be downloaded (see
//! [`catalog`]) and the version a project asks for (see [`requirements`]).
//!
//! It contributes the extension `maven` (implementation `maven`) to the toolchains plugin's
//! point `org.devlive.devforge.toolchains.provider`. The toolchains plugin calls:
//!
//! - `detect` → `{toolchains: [..]}` in the toolchains plugin's shape;
//! - `remoteOptions` → `{vendors: [{id, name}], versions: [{major, earlyAccess}]}`;
//! - `listRemote` (a [`catalog::Query`]) → `{packages: [..]}`;
//! - `resolve` (`{id}`) → where the release is downloaded from and its SHA-512;
//! - `verify` (`{dir}`) → `{toolchain}`: the Maven unpacked in `dir`;
//! - `requirements` (`{project}`) → `{requirements: [..]}`, strongest first.
//!
//! It also imports Maven projects: the extension `maven` (implementation `maven-import`) of the
//! platform's point `org.devlive.devforge.platform.projectImporter` answers `import`
//! (`{project}`) with the project's model read from its POM files (see [`import`]), then reads
//! the project the way Maven does in the background (see [`full`]), on the JVM Bridge plugin's
//! sidecar, and asks the IDE to import again once it knows more.

pub mod catalog;
pub mod detect;
pub mod full;
pub mod import;
pub mod pom;
pub mod requirements;
pub mod xml;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Host, Plugin, TASK_CANCELLED};
use serde_json::{Value, json};

use crate::catalog::{Cache, Query};
use crate::detect::{Places, detect};

/// The full imports: running, and the last answers by project with their fingerprints.
#[derive(Debug, Default)]
struct FullImports {
    running: Mutex<BTreeSet<PathBuf>>,
    answers: Mutex<HashMap<PathBuf, (String, Value)>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// The Maven plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct MavenPlugin {
    /// Where to look; this machine's unless a test says otherwise.
    places: Option<Places>,
    catalog: Cache,
    full: Arc<FullImports>,
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

fn home() -> Option<PathBuf> {
    env_dir("HOME").or_else(|| env_dir("USERPROFILE"))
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
        return Err(Error::new("maven.catalog-unreachable").with("status", read.status.to_string()));
    }
    Ok(read.text)
}

/// A file that may not be there: `None` unless it is.
fn fetch_file(host: &Host, url: &str) -> Result<Option<String>> {
    let read = host.fetch(url, None)?;
    Ok((read.status == 200).then_some(read.text))
}

impl MavenPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// The plugin looking for Maven in `places`.
    pub fn with_places(places: Places) -> Self {
        Self {
            places: Some(places),
            ..Self::default()
        }
    }

    /// The project's model: the fast import, refined with the last full import's answer; a
    /// full import starts in the background when that answer is missing or out of date.
    fn import(&self, host: &Host, project: &Path) -> Result<Value> {
        let home = home();
        let fast = import::import_project(project, home.as_deref())?;
        let poms = full::poms_of(&fast);
        let settings = home
            .as_ref()
            .and_then(|h| std::fs::read_to_string(h.join(".m2").join("settings.xml")).ok())
            .unwrap_or_default();
        let fingerprint = full::fingerprint(&poms, &settings);
        let data = env_dir("DEVFORGE_PLUGIN_DATA");
        let remembered = lock(&self.full.answers).get(project).cloned();
        let known = remembered.or_else(|| {
            let kept = full::load(data.as_deref()?, project)?;
            lock(&self.full.answers).insert(project.to_path_buf(), kept.clone());
            Some(kept)
        });
        let current = known.as_ref().is_some_and(|(made, _)| *made == fingerprint);
        if !current
            && let (Some(home), Some(dir)) = (home.as_deref(), env_dir("DEVFORGE_PLUGIN_DIR"))
        {
            let job = Job {
                project: project.to_path_buf(),
                fingerprint,
                params: full::request(
                    &poms,
                    &import::local_repository(home),
                    &full::parse_settings(&settings),
                ),
                classpath: full::classpath(&dir),
                data,
            };
            start_full(host, &self.full, job);
        }
        // Until the new answer comes, the last one is closer than none.
        Ok(match known {
            Some((_, answer)) => full::refine(&fast, &answer),
            None => fast,
        })
    }

    fn versions(&mut self, host: &Host) -> Result<Vec<catalog::Version>> {
        let text = self
            .catalog
            .get(&catalog::metadata_url(), |url| fetch_list(host, url))?;
        catalog::parse_versions(&text)
    }
}

impl Plugin for MavenPlugin {
    fn call_extension(
        &mut self,
        host: &Host,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("maven", "detect") => {
                let places = self.places.clone().unwrap_or_else(Places::current);
                Ok(json!({ "toolchains": detect(&places) }))
            }
            ("maven", "remoteOptions") => {
                let versions = self.versions(host)?;
                Ok(json!({
                    "vendors": catalog::vendors(),
                    "versions": catalog::majors(&versions),
                }))
            }
            ("maven", "listRemote") => {
                let query: Query = if args.is_null() {
                    Query::default()
                } else {
                    parse(args)?
                };
                let versions = self.versions(host)?;
                Ok(json!({ "packages": catalog::packages(&versions, &query) }))
            }
            ("maven", "resolve") => {
                let IdArgs { id } = parse(args)?;
                let resolved = catalog::resolve(&id, cfg!(windows), |url| fetch_file(host, url))?;
                serde_json::to_value(resolved)
                    .map_err(|e| Error::new("plugin.result.invalid").with("reason", e.to_string()))
            }
            ("maven", "requirements") => {
                let ProjectArgs { project } = parse(args)?;
                Ok(json!({ "requirements": requirements::read(&project) }))
            }
            ("maven", "verify") => {
                let DirArgs { dir } = parse(args)?;
                Ok(json!({ "toolchain": detect::verify(&dir)? }))
            }
            ("maven-import", "import") => {
                let ProjectArgs { project } = parse(args)?;
                self.import(host, &project)
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&mut self, host: &Host, topic: &str, event: Value) {
        let Some(key) = event.get("key").and_then(Value::as_str) else {
            return;
        };
        if topic != TASK_CANCELLED || !key.starts_with(full::TASK_PREFIX) {
            return;
        }
        let (host, key) = (host.clone(), key.to_string());
        // Asking the IDE waits for its answer: not on the worker.
        let _ = std::thread::Builder::new()
            .name("maven-cancel".into())
            .spawn(move || {
                let args = json!({ "key": key });
                let timeout = std::time::Duration::from_secs(10);
                if let Err(error) = host.call_service(full::INTERFACE, "cancel", args, timeout) {
                    eprintln!("maven: the full import could not be cancelled: {error}");
                }
            });
    }
}

/// One full import to run.
struct Job {
    project: PathBuf,
    fingerprint: String,
    params: Value,
    classpath: Vec<String>,
    data: Option<PathBuf>,
}

/// Runs `job` on a thread of its own as a cancellable task, unless one runs for its project:
/// asks the JVM Bridge plugin's sidecar, keeps the answer, and asks the IDE to import the
/// project again so the answer reaches the model.
fn start_full(host: &Host, imports: &Arc<FullImports>, job: Job) {
    if !lock(&imports.running).insert(job.project.clone()) {
        return;
    }
    let (host, shared) = (host.clone(), Arc::clone(imports));
    let project = job.project.clone();
    let spawned = std::thread::Builder::new()
        .name("maven-full-import".into())
        .spawn(move || {
            run_full(&host, &shared, &job);
            lock(&shared.running).remove(&job.project);
        });
    if spawned.is_err() {
        lock(&imports.running).remove(&project);
    }
}

fn run_full(host: &Host, imports: &FullImports, job: &Job) {
    let key = format!("{}{}", full::TASK_PREFIX, job.project.display());
    let name = job
        .project
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let Ok(task) = host.start_task(&key, "task.fullImport", json!({ "project": name }), true)
    else {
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
    let problems = answer["problems"].as_array().into_iter().flatten().chain(
        answer["modules"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|module| module["problems"].as_array().into_iter().flatten()),
    );
    for problem in problems.take(100) {
        let text = format!(
            "{}: {}",
            problem["pom"].as_str().unwrap_or_default(),
            problem["message"].as_str().unwrap_or_default()
        );
        let _ = task.log("warn", &text);
    }
    if let Some(data) = &job.data
        && let Err(error) = full::save(data, &job.project, &job.fingerprint, &answer)
    {
        let _ = task.log("warn", &error.to_string());
    }
    lock(&imports.answers).insert(job.project.clone(), (job.fingerprint.clone(), answer));
    let _ = task.succeed();
    if let Err(error) = host.request("workspace/reimport", json!({ "project": job.project })) {
        eprintln!("maven: the project could not be imported again: {error}");
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
