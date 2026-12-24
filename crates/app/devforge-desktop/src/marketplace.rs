//! The marketplace: plugins offered by plugin repositories (TUF repositories, see
//! `devforge-plugin-repository`), to browse, install, update, and to disable once revoked.
//!
//! Repositories are the official one, when the build knows it (`DEVFORGE_MARKETPLACE_URL` and
//! the trusted root JSON `DEVFORGE_MARKETPLACE_ROOT` at compile time), and those the user adds
//! in the settings (`marketplace.repositories`: `{name, url, root}`, the URL `http(s)://` or a
//! folder, the root the path of the `root.json` file trusted for it), such as a company
//! mirror. Installing downloads the package, checks it against the repository's metadata, and
//! hands it to the plugin manager's review (`plugins/install` finishes it), the same as a
//! package from disk.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use devforge_base::{Error, Result};
use devforge_download::HttpRequest;
use devforge_plugin_manager::PluginState;
use devforge_plugin_manifest::{Edition, Manifest};
use devforge_plugin_repository::{LocalTransport, Offer, RepositoryClient};
use devforge_plugin_resolver::Environment;
use devforge_plugin_sign::Fetch;
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::downloads::Downloads;
use crate::plugins::{PackageInfo, Plugins, environment};
use crate::sessions::{Windows, from_value, to_value};
use crate::settings::SettingsService;

/// What pages hear when the marketplace changed (refreshed, revoked plugins disabled).
pub const CHANGED: &str = "marketplace/changed";
const SECTION: &str = "marketplace";
const OFFICIAL: &str = "official";
/// How often repositories are checked in the background.
const EVERY: std::time::Duration = std::time::Duration::from_secs(6 * 60 * 60);

/// A repository as the user or the build declares it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Declared {
    pub name: String,
    pub url: String,
    /// The path of the trusted `root.json`.
    pub root: String,
}

/// A repository to read: its id, name, address, and trusted root (or why it has none).
struct Definition {
    id: String,
    name: String,
    url: String,
    root: Result<Vec<u8>>,
}

/// Reads a repository over HTTP through the user's network settings.
struct HttpFetch {
    base: String,
    downloads: Arc<Downloads>,
}

impl Fetch for HttpFetch {
    fn fetch(&self, path: &str, limit: u64) -> Result<Option<Vec<u8>>> {
        let url = format!("{}/{path}", self.base);
        let request = HttpRequest {
            method: "GET".to_string(),
            url: url.clone(),
            headers: Vec::new(),
            body: None,
            ..Default::default()
        };
        let response = self.downloads.downloader()?.send(&request, limit)?;
        match response.status {
            404 => Ok(None),
            200..=299 => Ok(Some(response.body)),
            status => Err(Error::new("download.http-status")
                .with("status", status.to_string())
                .with("url", url)),
        }
    }
}

/// Reads a repository at `url`: over HTTP through the network settings, or from a folder.
pub(crate) fn repository_fetch(url: &str, downloads: &Arc<Downloads>) -> Arc<dyn Fetch> {
    if url.starts_with("http://") || url.starts_with("https://") {
        Arc::new(HttpFetch {
            base: url.trim_end_matches('/').to_string(),
            downloads: Arc::clone(downloads),
        })
    } else {
        Arc::new(LocalTransport::new(PathBuf::from(
            url.trim_start_matches("file://"),
        )))
    }
}

/// A repository's state, for the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryView {
    pub id: String,
    pub name: String,
    pub url: String,
    /// The error code of its last refresh, if it failed.
    pub problem: Option<String>,
}

/// An installed plugin version a repository revoked (and that was disabled for it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevokedView {
    pub id: String,
    pub label: String,
    pub version: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketView {
    pub repositories: Vec<RepositoryView>,
    pub revoked: Vec<RevokedView>,
    /// How many installed plugins have a newer version on offer.
    pub updates: usize,
    /// Whether any repository has been read since the start.
    pub refreshed: bool,
}

/// A plugin on offer: its newest version this IDE can run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub vendor: Option<String>,
    pub category: Option<String>,
    pub edition: Edition,
    pub version: String,
    pub repository: String,
    pub path: String,
    pub size: u64,
    /// The version installed, if any.
    pub installed: Option<String>,
    /// Whether it is newer than the one installed.
    pub update: bool,
}

#[derive(Default)]
struct State {
    /// By repository id: the client, and what it was made from (address and root hash).
    clients: BTreeMap<String, (String, RepositoryClient)>,
    problems: BTreeMap<String, String>,
    revoked: Vec<RevokedView>,
    refreshed: bool,
}

pub struct Marketplace {
    plugins: Arc<Plugins>,
    downloads: Arc<Downloads>,
    settings: Arc<SettingsService>,
    cache: OnceLock<PathBuf>,
    state: Mutex<State>,
    windows: OnceLock<Arc<Windows>>,
}

impl std::fmt::Debug for Marketplace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Marketplace")
            .field("cache", &self.cache.get())
            .finish_non_exhaustive()
    }
}

fn lock(state: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether this IDE can run a plugin of `manifest` (its platform range and API packages; the
/// operating system and architecture are checked when the package is unpacked).
pub fn compatible(manifest: &Manifest, environment: &Environment) -> bool {
    let compatibility = &manifest.compatibility;
    compatibility
        .platform
        .as_ref()
        .is_none_or(|range| range.matches(&environment.platform))
        && compatibility.api.iter().all(|(name, range)| {
            environment
                .api
                .get(name)
                .is_some_and(|version| range.matches(version))
        })
}

impl Marketplace {
    pub fn new(
        plugins: Arc<Plugins>,
        downloads: Arc<Downloads>,
        settings: Arc<SettingsService>,
    ) -> Self {
        Self {
            plugins,
            downloads,
            settings,
            cache: OnceLock::new(),
            state: Mutex::new(State::default()),
            windows: OnceLock::new(),
        }
    }

    /// Where checked repository metadata and downloads are kept.
    pub fn set_cache(&self, dir: PathBuf) {
        let _ = self.cache.set(dir);
    }

    pub fn set_windows(&self, windows: Arc<Windows>) {
        let _ = self.windows.set(windows);
    }

    fn definitions(&self) -> Vec<Definition> {
        let mut found = Vec::new();
        if let (Some(url), Some(root)) = (
            option_env!("DEVFORGE_MARKETPLACE_URL").filter(|u| !u.is_empty()),
            option_env!("DEVFORGE_MARKETPLACE_ROOT").filter(|r| !r.is_empty()),
        ) {
            found.push(Definition {
                id: OFFICIAL.to_string(),
                name: "DevForge Marketplace".to_string(),
                url: url.to_string(),
                root: Ok(root.as_bytes().to_vec()),
            });
        }
        let declared: Vec<Declared> = self
            .settings
            .settings()
            .get(&format!("{SECTION}.repositories"))
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        for repository in declared {
            let root = std::fs::read(repository.root.trim()).map_err(|e| {
                Error::new("marketplace.root-unreadable")
                    .with("path", repository.root.clone())
                    .with("reason", e.kind().to_string())
            });
            let url = repository.url.trim().trim_end_matches('/').to_string();
            found.push(Definition {
                id: format!("{:x}", Sha256::digest(url.as_bytes()))[..12].to_string(),
                name: repository.name,
                url,
                root,
            });
        }
        found
    }

    /// Reads every repository again, then disables installed plugin versions they revoke.
    pub fn refresh(&self) -> MarketView {
        let definitions = self.definitions();
        {
            let mut state = lock(&self.state);
            let known: Vec<&str> = definitions.iter().map(|d| d.id.as_str()).collect();
            state.clients.retain(|id, _| known.contains(&id.as_str()));
            state.problems.clear();
            for definition in &definitions {
                if let Err(error) = self.refresh_one(&mut state, definition) {
                    tracing::info!(code = error.code(), %error, repository = definition.url, "a plugin repository was not read");
                    state
                        .problems
                        .insert(definition.id.clone(), error.code().to_string());
                }
            }
            state.refreshed = true;
        }
        self.enforce_revocations();
        let view = self.view();
        if let Some(windows) = self.windows.get() {
            windows.notify_all(CHANGED, json!(view));
        }
        view
    }

    fn refresh_one(&self, state: &mut State, definition: &Definition) -> Result<()> {
        let root = definition.root.as_ref().map_err(Clone::clone)?;
        let made_of = format!("{}#{:x}", definition.url, Sha256::digest(root));
        if state
            .clients
            .get(&definition.id)
            .is_none_or(|(known, _)| *known != made_of)
        {
            let cache = self
                .cache
                .get()
                .map(|dir| dir.join("repositories").join(&definition.id));
            let client = RepositoryClient::new(
                root,
                repository_fetch(&definition.url, &self.downloads),
                cache,
                now_ms,
            )?;
            state
                .clients
                .insert(definition.id.clone(), (made_of, client));
        }
        let (_, client) = state
            .clients
            .get_mut(&definition.id)
            .ok_or_else(|| Error::new("marketplace.repository-unknown"))?;
        client.update()
    }

    /// Disables installed plugin versions a repository revokes, and remembers them.
    fn enforce_revocations(&self) {
        let mut revoked = Vec::new();
        let records = self.plugins.registry().list();
        {
            let state = lock(&self.state);
            for record in &records {
                let id = record.manifest.id().as_str();
                let version = &record.manifest.plugin.version;
                let found = state
                    .clients
                    .values()
                    .find_map(|(_, client)| client.is_revoked(id, version).cloned());
                if let Some(found) = found {
                    revoked.push((
                        record.manifest.id().clone(),
                        record.state,
                        RevokedView {
                            id: id.to_string(),
                            label: self.plugins.label_of(record.manifest.id()),
                            version: version.to_string(),
                            reason: found.reason,
                        },
                    ));
                }
            }
        }
        for (id, state, _) in &revoked {
            if *state != PluginState::Disabled
                && let Err(error) = self.plugins.set_enabled(id, false)
            {
                tracing::warn!(code = error.code(), %error, plugin = id.as_str(), "a revoked plugin was not disabled");
            }
        }
        lock(&self.state).revoked = revoked.into_iter().map(|(_, _, view)| view).collect();
    }

    /// The repositories and what they found, as of the last refresh.
    pub fn view(&self) -> MarketView {
        let definitions = self.definitions();
        let state = lock(&self.state);
        let updates = self
            .entries_locked(&state, "", "en")
            .iter()
            .filter(|e| e.update)
            .count();
        MarketView {
            repositories: definitions
                .into_iter()
                .map(|d| RepositoryView {
                    problem: state.problems.get(&d.id).cloned(),
                    id: d.id,
                    name: d.name,
                    url: d.url,
                })
                .collect(),
            revoked: state.revoked.clone(),
            updates,
            refreshed: state.refreshed,
        }
    }

    /// The plugins on offer whose id, name or description holds `query` (any case), named in
    /// `locale`: for each, its newest version not revoked that this IDE can run.
    pub fn entries(&self, query: &str, locale: &str) -> Vec<Entry> {
        let state = lock(&self.state);
        self.entries_locked(&state, query, locale)
    }

    fn entries_locked(&self, state: &State, query: &str, locale: &str) -> Vec<Entry> {
        let environment = environment();
        let mut best: BTreeMap<String, (String, Offer)> = BTreeMap::new();
        for (repository, (_, client)) in &state.clients {
            for offer in client.offers() {
                if offer.revoked.is_some() || !compatible(&offer.manifest, &environment) {
                    continue;
                }
                let id = offer.manifest.id().to_string();
                if best
                    .get(&id)
                    .is_none_or(|(_, known)| offer.version() > known.version())
                {
                    best.insert(id, (repository.clone(), offer));
                }
            }
        }
        let installed: BTreeMap<String, semver::Version> = self
            .plugins
            .registry()
            .list()
            .into_iter()
            .map(|r| {
                (
                    r.manifest.id().to_string(),
                    r.manifest.plugin.version.clone(),
                )
            })
            .collect();
        let query = query.trim().to_lowercase();
        best.into_iter()
            .filter_map(|(id, (repository, offer))| {
                let name = offer.text(locale, "name").unwrap_or(&id).to_string();
                let description = offer.text(locale, "description").map(str::to_string);
                let matches = query.is_empty()
                    || [Some(&id), Some(&name), description.as_ref()]
                        .into_iter()
                        .flatten()
                        .any(|text| text.to_lowercase().contains(&query));
                if !matches {
                    return None;
                }
                let have = installed.get(&id);
                let plugin = &offer.manifest.plugin;
                Some(Entry {
                    update: have.is_some_and(|v| offer.version() > v),
                    installed: have.map(ToString::to_string),
                    vendor: plugin.vendor.as_ref().map(|v| v.name.clone()),
                    category: plugin.category.clone(),
                    edition: plugin.edition,
                    version: offer.version().to_string(),
                    size: offer.length,
                    path: offer.path,
                    id,
                    name,
                    description,
                    repository,
                })
            })
            .collect()
    }

    /// Downloads the package `path` of `repository`, checks it against the repository's
    /// metadata and stages it for review, as installing from disk does.
    pub fn stage(&self, repository: &str, path: &str) -> Result<PackageInfo> {
        let bytes = {
            let state = lock(&self.state);
            let (_, client) = state.clients.get(repository).ok_or_else(|| {
                Error::new("marketplace.repository-unknown").with("repository", repository)
            })?;
            client.fetch_package(path)?
        };
        let dir = self
            .cache
            .get()
            .cloned()
            .unwrap_or_else(std::env::temp_dir)
            .join("downloads");
        std::fs::create_dir_all(&dir)
            .map_err(|e| Error::new("marketplace.download-failed").with("reason", e.to_string()))?;
        let file = dir.join(format!("{:x}.dfp", Sha256::digest(path.as_bytes())));
        std::fs::write(&file, &bytes)
            .map_err(|e| Error::new("marketplace.download-failed").with("reason", e.to_string()))?;
        let staged = self.plugins.inspect(&file);
        let _ = std::fs::remove_file(&file);
        staged
    }

    /// Reads the repositories now and every few hours after, when there are any.
    pub fn start(self: &Arc<Self>) {
        if self.definitions().is_empty() {
            return;
        }
        let this = Arc::downgrade(self);
        let started = std::thread::Builder::new()
            .name("marketplace".into())
            .spawn(move || {
                while let Some(marketplace) = this.upgrade() {
                    marketplace.refresh();
                    drop(marketplace);
                    std::thread::sleep(EVERY);
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "plugin repositories will be read only when asked");
        }
    }

    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("marketplace/state", move |_params, _context| {
            to_value(&this.view())
        })?;
        let this = Arc::clone(self);
        router.request("marketplace/refresh", move |_params, _context| {
            to_value(&this.refresh())
        })?;
        let this = Arc::clone(self);
        router.request("marketplace/list", move |params, _context| {
            let ListParams { query, locale } = from_value(params)?;
            to_value(&this.entries(&query, &locale))
        })?;
        let this = Arc::clone(self);
        router.request("marketplace/install", move |params, _context| {
            let InstallParams { repository, path } = from_value(params)?;
            to_value(&this.stage(&repository, &path)?)
        })?;
        Ok(())
    }
}

#[derive(Deserialize)]
struct ListParams {
    #[serde(default)]
    query: String,
    #[serde(default = "english")]
    locale: String,
}

fn english() -> String {
    "en".to_string()
}

#[derive(Deserialize)]
struct InstallParams {
    repository: String,
    path: String,
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
#[path = "marketplace_test.rs"]
mod tests;
