//! The JVM repository plugin's code: the artifacts on this machine and their sources, for the
//! build tool plugins that depend on it.
//!
//! It provides the service `devforge:jvm-repository/artifacts@1.0.0` (implementation
//! `artifacts`):
//!
//! - `search {text, limit?}` → `{artifacts: [{group, artifact, versions}]}`: the artifacts of the
//!   local repositories whose `group:artifact` holds every word of `text` (see [`index`]);
//! - `versions {group, artifact}` → `{versions: [{version, jar?, sources?, javadoc?}]}`, newest
//!   first;
//! - `sources {artifacts: [{group, artifact, version}], download?}` → `{sources: [{group,
//!   artifact, version, path}]}`: the sources jar of each, `null` when there is none; with
//!   `download`, those missing are downloaded from Maven Central first, as a task (see
//!   [`sources`]);
//! - `refresh` → builds the index again.
//!
//! The index is built when first needed and again when it is an hour old, and kept in the
//! plugin's data folder between runs.

pub mod index;
pub mod sources;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, DownloadRequest, Host, Reply, SerialPlugin, ServiceCall};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::index::Index;
use crate::sources::Coordinates;

/// The service's implementation.
pub const IMPLEMENTATION: &str = "artifacts";
/// Results of `search` when the caller names no limit, and at most.
pub const SEARCH_LIMIT: usize = 50;
pub const SEARCH_MAX: usize = 500;
/// The task that downloads sources jars.
pub const TASK: &str = "jvm-repository.sources";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

#[derive(Debug, Deserialize)]
struct SearchArgs {
    text: String,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct VersionsArgs {
    group: String,
    artifact: String,
}

#[derive(Debug, Deserialize)]
struct SourcesArgs {
    artifacts: Vec<Coordinates>,
    #[serde(default)]
    download: bool,
}

/// The JVM repository plugin as the IDE runs it.
#[derive(Debug, Clone, Default)]
pub struct RepositoryPlugin {
    /// The user's home, where the repositories are.
    home: Option<PathBuf>,
    /// The plugin's data folder.
    data: Option<PathBuf>,
    index: Arc<Mutex<Option<Index>>>,
    /// One build or download at a time.
    busy: Arc<Mutex<()>>,
}

impl RepositoryPlugin {
    pub fn new() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        Self::with_dirs(
            var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }),
            var("DEVFORGE_PLUGIN_DATA"),
        )
    }

    pub fn with_dirs(home: Option<PathBuf>, data: Option<PathBuf>) -> Self {
        Self {
            home,
            data,
            ..Self::default()
        }
    }

    fn index_file(&self) -> Option<PathBuf> {
        Some(self.data.as_ref()?.join("index.json"))
    }

    /// The index: kept, unless stale or `again`; else built now.
    pub fn index(&self, again: bool) -> Result<Index> {
        if !again && let Some(index) = lock(&self.index).as_ref().filter(|index| !index.stale()) {
            return Ok(index.clone());
        }
        let _one = lock(&self.busy);
        if !again {
            if let Some(index) = lock(&self.index).as_ref().filter(|index| !index.stale()) {
                return Ok(index.clone());
            }
            if let Some(kept) = self
                .index_file()
                .and_then(|file| Index::load(&file))
                .filter(|index| !index.stale())
            {
                *lock(&self.index) = Some(kept.clone());
                return Ok(kept);
            }
        }
        let home = self
            .home
            .as_deref()
            .ok_or_else(|| Error::new("jvm-repository.no-home"))?;
        let built = index::build(&index::maven_repository(home), &index::gradle_cache(home));
        if let Some(file) = self.index_file()
            && let Err(error) = built.save(&file)
        {
            eprintln!("jvm-repository: the index could not be kept: {error}");
        }
        *lock(&self.index) = Some(built.clone());
        Ok(built)
    }

    fn search(&self, args: SearchArgs) -> Result<Value> {
        let index = self.index(false)?;
        let limit = args.limit.unwrap_or(SEARCH_LIMIT).min(SEARCH_MAX);
        Ok(json!({ "artifacts": index.search(&args.text, limit) }))
    }

    fn versions(&self, args: &VersionsArgs) -> Result<Value> {
        let index = self.index(false)?;
        let versions = index
            .get(&args.group, &args.artifact)
            .map(|artifact| artifact.versions.clone())
            .unwrap_or_default();
        Ok(json!({ "versions": versions }))
    }

    fn sources(&self, host: &Host, args: SourcesArgs) -> Result<Value> {
        for coordinates in &args.artifacts {
            coordinates.check()?;
        }
        let index = self.index(false)?;
        let data = self.data.as_deref();
        let mut found: Vec<Option<PathBuf>> = args
            .artifacts
            .iter()
            .map(|coordinates| sources::local(&index, data, coordinates))
            .collect();
        let missing: Vec<usize> = (0..found.len()).filter(|&i| found[i].is_none()).collect();
        if args.download && !missing.is_empty() {
            let _one = lock(&self.busy);
            let task = host.start_task(
                TASK,
                "task.sources",
                json!({ "count": missing.len() }),
                false,
            )?;
            for (done, &at) in missing.iter().enumerate() {
                let coordinates = &args.artifacts[at];
                let _ = task.progress(Some(done as f32 / missing.len() as f32), None);
                match download(host, data, coordinates) {
                    Ok(path) => found[at] = path,
                    Err(error) => {
                        let _ = task.log(
                            "warn",
                            &format!(
                                "{}:{}:{}: {}",
                                coordinates.group,
                                coordinates.artifact,
                                coordinates.version,
                                error.code()
                            ),
                        );
                    }
                }
            }
            let _ = task.succeed();
        }
        let answer: Vec<Value> = args
            .artifacts
            .iter()
            .zip(found)
            .map(|(coordinates, path)| {
                json!({
                    "group": coordinates.group,
                    "artifact": coordinates.artifact,
                    "version": coordinates.version,
                    "path": path,
                })
            })
            .collect();
        Ok(json!({ "sources": answer }))
    }

    fn serve(&self, host: &Host, call: ServiceCall) -> Result<Value> {
        match call.method.as_str() {
            "search" => self.search(parse(call.args)?),
            "versions" => self.versions(&parse(call.args)?),
            "sources" => self.sources(host, parse(call.args)?),
            "refresh" => {
                let index = self.index(true)?;
                Ok(json!({ "artifacts": index.artifacts.len() }))
            }
            other => Err(Error::new("plugin.service.unsupported")
                .with("implementation", call.implementation.clone())
                .with("method", other)),
        }
    }
}

/// Downloads the sources jar of `coordinates` into the data folder; `None` when Central has
/// none.
fn download(
    host: &Host,
    data: Option<&Path>,
    coordinates: &Coordinates,
) -> Result<Option<PathBuf>> {
    if data.is_none() {
        return Err(Error::new("jvm-repository.no-data"));
    }
    let url = coordinates.url();
    let mut fetch = |url: &str| -> Result<Option<String>> {
        let read = host.fetch(url, Some(4096))?;
        Ok((read.status == 200).then_some(read.text))
    };
    let Some(sha1) = fetch(&format!("{url}.sha1"))? else {
        return Ok(None);
    };
    let sha1 = sources::parse_sha1(&sha1)
        .ok_or_else(|| Error::new("jvm-repository.checksum-unavailable"))?;
    let checksum = sources::checksum(&url, &mut fetch)?;
    let checked = checksum.is_some();
    let done = host.download(&DownloadRequest {
        url,
        path: coordinates.kept(),
        checksum,
        size: None,
        task: Some(TASK.to_string()),
        on_behalf_of: None,
    })?;
    let path = PathBuf::from(done.path);
    if !checked {
        sources::check_sha1(&path, &sha1)?;
    }
    Ok(Some(path))
}

impl SerialPlugin for RepositoryPlugin {
    fn call_service(&mut self, host: &Cx, call: ServiceCall, reply: Reply) {
        if call.implementation != IMPLEMENTATION {
            reply.send(Err(Error::new("plugin.service.unsupported")
                .with("implementation", call.implementation)));
            return;
        }
        let (this, host) = (self.clone(), host.host().clone());
        // Building the index and downloading take long: never on the worker.
        let _ = std::thread::Builder::new()
            .name("jvm-repository".into())
            .spawn(move || reply.send(this.serve(&host, call)));
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
