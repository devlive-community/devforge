//! Plugin resources: large external components (a language server, a debug adapter) that a
//! plugin declares under `[[resources]]` in its manifest and has the IDE download when it first
//! needs them, instead of shipping them in its package.
//!
//! A process plugin asks with `resources/ensure` (`{id, task?, onBehalfOf?}`) and gets
//! `{path, version}`; with `onBehalfOf`, the resource is that plugin's, which must contribute to
//! one of the caller's extension points (else `plugin.resource.not-contributor`):
//! the unpacked directory of an archive, the file otherwise. The declaration for this machine's
//! platform (`<os>-<arch>`) is preferred over one for `any`. The download goes through the
//! IDE's downloader (proxy, mirror rules, extra certificate authorities), is checked against
//! the declared size and sha256 and is kept once for every plugin declaring the same
//! resource. With `task` (the key of one of the plugin's running tasks), the task shows the
//! progress, and cancelling it stops the download. Resources a plugin no longer has are let go
//! when it is uninstalled, and removed once no plugin uses them.
//!
//! The user is asked before a download (see download_consent.rs), by the declaration's version,
//! size and licence and by what `component` (`{name, why?, setting?, wanted?}`) adds.
//!
//! Errors: `plugin.resource.unknown` (`plugin`, `resource`), `task.cancelled`, and the
//! store's `plugin.resource.*` codes.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_download::DownloadRequest;
use devforge_plugin_manager::{Fetcher, ResourceStore};
use devforge_plugin_manifest::{Manifest, ResourceDecl};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::download_consent::{Component, DownloadConsent};
use crate::downloads::Downloads;
use crate::downloads::{ASKING, LOADED, LOADING, megabytes};
use crate::sessions::lock;
use crate::settings::SettingsService;
use crate::tasks::Tasks;

/// How often a download tells its task how far it got.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

#[derive(Debug, Deserialize)]
struct EnsureParams {
    id: String,
    #[serde(default)]
    task: Option<String>,
    #[serde(default)]
    component: Component,
}

/// This machine's platform as resource declarations name it: `macos-aarch64`.
pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

pub struct PluginResources {
    store: ResourceStore,
    downloads: Arc<Downloads>,
    settings: Arc<SettingsService>,
    tasks: Option<Arc<Tasks>>,
    consent: Option<Arc<DownloadConsent>>,
    /// Downloads running for plugins' tasks, to stop when the task is cancelled.
    running: Mutex<HashMap<(PluginId, String), CancellationToken>>,
}

impl std::fmt::Debug for PluginResources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginResources")
            .field("root", &self.store.root())
            .finish_non_exhaustive()
    }
}

impl PluginResources {
    /// Resources kept in `root`.
    pub fn new(
        root: PathBuf,
        downloads: Arc<Downloads>,
        settings: Arc<SettingsService>,
    ) -> Result<Self> {
        Ok(Self {
            store: ResourceStore::open(root)?,
            downloads,
            settings,
            tasks: None,
            consent: None,
            running: Mutex::default(),
        })
    }

    /// Lets downloads show their progress on the plugin's task.
    #[must_use]
    pub fn with_tasks(mut self, tasks: Arc<Tasks>) -> Self {
        self.tasks = Some(tasks);
        self
    }

    /// Has the user asked before a download.
    #[must_use]
    pub fn with_consent(mut self, consent: Arc<DownloadConsent>) -> Self {
        self.consent = Some(consent);
        self
    }

    /// `about` with what `manifest` declares of its resource `id`, and whether it is here.
    pub fn component(
        &self,
        manifest: &Manifest,
        id: &str,
        about: Component,
    ) -> Result<(Component, bool)> {
        let decl = declared(manifest, id)?;
        Ok((describe(decl, about), self.store.is_present(decl)))
    }

    pub fn store(&self) -> &ResourceStore {
        &self.store
    }

    /// The user cancelled `plugin`'s task `key`: stops the download running for it.
    pub fn task_cancelled(&self, plugin: &PluginId, key: &str) {
        if let Some(token) = lock(&self.running).get(&(plugin.clone(), key.to_string())) {
            token.cancel();
        }
    }

    /// Answers `plugin`'s `resources/ensure`; `manifest` is its manifest.
    /// `owner`'s resource (`manifest` is its manifest), asked for by `caller`, whose task
    /// shows the progress.
    pub fn ensure(
        &self,
        owner: &PluginId,
        manifest: &Manifest,
        caller: &PluginId,
        params: Value,
    ) -> Result<Value> {
        let params: EnsureParams = crate::sessions::from_value(params)?;
        let decl = declared(manifest, &params.id)?;
        let token = CancellationToken::new();
        let key = params.task.clone().map(|task| (caller.clone(), task));
        if let Some(key) = &key {
            lock(&self.running).insert(key.clone(), token.clone());
        }
        let fetcher = DownloadFetcher {
            resources: self,
            plugin: caller,
            task: params.task.as_deref(),
            size: decl.size,
        };
        let settings = |key: &str| -> Vec<String> {
            match self.settings.settings().get(key) {
                Some(Value::String(url)) => vec![url.clone()],
                Some(Value::Array(urls)) => urls
                    .iter()
                    .filter_map(|url| url.as_str().map(str::to_string))
                    .collect(),
                _ => Vec::new(),
            }
        };
        let agreed = match &self.consent {
            Some(consent) if !self.store.is_present(decl) => {
                let waiting = |name: &str| {
                    self.say(
                        caller,
                        params.task.as_deref(),
                        ASKING,
                        ("name", name.into()),
                    );
                };
                consent.require(caller, describe(decl, params.component), &token, &waiting)
            }
            _ => Ok(()),
        };
        let outcome =
            agreed.and_then(|()| self.store.ensure(owner, decl, &settings, &fetcher, &token));
        if let Some(key) = &key {
            lock(&self.running).remove(key);
        }
        let path = outcome?;
        Ok(json!({ "path": path, "version": decl.version }))
    }

    /// `plugin` is gone: its resources are let go, and removed when nobody else uses them.
    pub fn plugin_removed(&self, plugin: &PluginId) {
        let outcome = self
            .store
            .release_plugin(plugin)
            .and_then(|()| self.store.collect_garbage());
        if let Err(error) = outcome {
            tracing::warn!(%plugin, %error, "a plugin's resources were not let go");
        }
    }

    fn say(&self, plugin: &PluginId, task: Option<&str>, text: &str, value: (&str, String)) {
        if let (Some(tasks), Some(task)) = (&self.tasks, task) {
            tasks.say(plugin, task, text, &[value]);
        }
    }

    fn progress(&self, plugin: &PluginId, task: &str, fraction: Option<f32>) {
        if let Some(tasks) = &self.tasks {
            tasks.plugin_notification(
                plugin,
                "task/progress",
                json!({ "key": task, "fraction": fraction }),
            );
        }
    }
}

/// `manifest`'s resource `id` for this machine.
fn declared<'a>(manifest: &'a Manifest, id: &str) -> Result<&'a ResourceDecl> {
    manifest.resource(id, &platform()).ok_or_else(|| {
        Error::new("plugin.resource.unknown")
            .with("plugin", manifest.plugin.id.as_str())
            .with("resource", id)
    })
}

/// `about` with what `decl` says; without a name the file's, as its id means nothing to users.
fn describe(decl: &ResourceDecl, about: Component) -> Component {
    Component {
        name: Some(about.name)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| decl.url.rsplit('/').next().unwrap_or(&decl.id).to_string()),
        version: Some(decl.version.clone()),
        license: decl.license.clone(),
        urls: vec![decl.url.clone()],
        size: Some(decl.size),
        ..about
    }
}

/// Fetches through the IDE's downloader into a file of its own, then hands the bytes over.
struct DownloadFetcher<'a> {
    resources: &'a PluginResources,
    plugin: &'a PluginId,
    task: Option<&'a str>,
    size: u64,
}

impl Fetcher for DownloadFetcher<'_> {
    fn fetch(&self, url: &str, out: &mut dyn Write, cancel: &CancellationToken) -> Result<()> {
        // Named by its URL, so a cancelled download goes on where it stopped next time.
        let file = self
            .resources
            .store
            .root()
            .join(format!(".fetch-{:016x}", fnv(url)));
        let mut request = DownloadRequest::new(url.to_string(), file.clone());
        request.size = Some(self.size);
        let mut last = Instant::now() - PROGRESS_EVERY;
        let mut progress = |p: devforge_download::Progress| {
            let Some(task) = self.task else {
                return;
            };
            let finished = p.total.is_some_and(|total| p.downloaded >= total);
            if last.elapsed() < PROGRESS_EVERY && !finished {
                return;
            }
            last = Instant::now();
            #[allow(clippy::cast_precision_loss)]
            let fraction = p
                .total
                .filter(|total| *total > 0)
                .map(|total| (p.downloaded as f64 / total as f64).min(1.0) as f32);
            self.resources.progress(self.plugin, task, fraction);
        };
        let say = |text, value| self.resources.say(self.plugin, self.task, text, value);
        say(LOADING, ("url", url.to_string()));
        let outcome = std::fs::create_dir_all(self.resources.store.root())
            .map_err(|e| Error::new("plugin.resource.io").with("reason", e.to_string()))
            .and_then(|()| self.resources.downloads.downloader())
            .and_then(|downloader| downloader.download(&request, cancel, &mut progress))
            .and_then(|downloaded| {
                say(LOADED, ("size", megabytes(downloaded.size)));
                let mut input = File::open(&downloaded.path)
                    .map_err(|e| Error::new("plugin.resource.io").with("reason", e.to_string()))?;
                io::copy(&mut input, out)
                    .map(|_| ())
                    .map_err(|e| Error::new("plugin.resource.io").with("reason", e.to_string()))
            });
        // What arrived of a cancelled download is kept for the next try.
        if !matches!(&outcome, Err(error) if error.is_cancelled()) {
            let _ = std::fs::remove_file(&file);
            for suffix in [".part", ".part.json"] {
                let mut name = file.clone().into_os_string();
                name.push(suffix);
                let _ = std::fs::remove_file(name);
            }
        }
        outcome
    }
}

/// FNV-1a of `text`.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
#[path = "plugin_resources_test.rs"]
mod tests;
