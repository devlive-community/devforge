//! The marketplace: plugins offered by plugin repositories (TUF repositories, see
//! `devforge-plugin-repository`), to browse, install, update, and to disable once revoked.
//!
//! Repositories are the official one, when the build knows it (see [`Official::built_in`]), whose
//! packages come from its download service (see `marketplace_service`), and those the user adds
//! in the settings (`marketplace.repositories`: `{name, url, root}`, the URL `http(s)://` or a
//! folder, the root the path of the `root.json` file trusted for it), such as a company
//! mirror. Installing downloads the package, checks it against the repository's metadata, and
//! hands it to the plugin manager's review (`plugins/install` finishes it), the same as a
//! package from disk. What the plugin needs, or a pack brings, and is not installed is
//! downloaded with it, into the folder the plugin manager's catalog has for it.
//!
//! Plugins that used to ship with the application and are now downloaded ("moved") are
//! installed by themselves for who had them ([`Marketplace::adopt`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use devforge_base::{Error, PluginId, Result};
use devforge_download::HttpRequest;
use devforge_index::{IdLanguage, IdSyntax};
use devforge_plugin_manager::PluginState;
use devforge_plugin_manifest::{Edition, Manifest};
use devforge_plugin_repository::{LocalTransport, Offer, RepositoryClient};
use devforge_plugin_resolver::Environment;
use devforge_plugin_sign::Fetch;
use devforge_protocol::Router;
use devforge_store::rusqlite::params;
use devforge_store::{Migration, Store, sql_error};
use semver::VersionReq;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::downloads::Downloads;
use crate::marketplace_service::{Receipt, Service};
use crate::plugins::{PackageInfo, Plugins, environment};
use crate::sessions::{Windows, from_value, to_value};
use crate::settings::SettingsService;

/// What pages hear when the marketplace changed (refreshed, revoked plugins disabled).
pub const CHANGED: &str = "marketplace/changed";
const SECTION: &str = "marketplace";
const OFFICIAL: &str = "official";
/// What pages hear while packages are downloaded: `{path, done, total}`.
pub const PROGRESS: &str = "marketplace/progress";
/// What pages hear of moved plugins: `{state: "started", count}`, then
/// `{state: "finished", installed, failed}`.
pub const ADOPTING: &str = "marketplace/adopting";
/// How often repositories are checked in the background.
const EVERY: std::time::Duration = std::time::Duration::from_secs(6 * 60 * 60);
/// How soon they are while moved plugins still wait to be installed.
const SOON: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// How many packages are downloaded at once.
const AT_ONCE: usize = 4;
const NAMESPACE: &str = "marketplace";
const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    sql: "CREATE TABLE marketplace_moved (
              plugin TEXT PRIMARY KEY NOT NULL,
              done INTEGER NOT NULL
          );",
}];

/// The official repository: where its metadata is, the root trusted for it, and the service its
/// packages are downloaded through (the repository itself without one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Official {
    pub url: String,
    pub root: Vec<u8>,
    pub service: Option<Service>,
}

impl Official {
    /// The one the build knows: `DEVFORGE_MARKETPLACE_URL`, the trusted root JSON
    /// `DEVFORGE_MARKETPLACE_ROOT` and `DEVFORGE_MARKETPLACE_SERVICE` at compile time.
    pub fn built_in() -> Option<Self> {
        let given = |value: Option<&'static str>| value.filter(|v| !v.trim().is_empty());
        Some(Self {
            url: given(option_env!("DEVFORGE_MARKETPLACE_URL"))?.to_string(),
            root: given(option_env!("DEVFORGE_MARKETPLACE_ROOT"))?
                .as_bytes()
                .to_vec(),
            service: given(option_env!("DEVFORGE_MARKETPLACE_SERVICE")).map(Service::new),
        })
    }
}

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

/// A package to download.
struct Wanted {
    repository: String,
    offer: Offer,
}

/// What installing several plugins did.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub installed: Vec<PluginId>,
    pub failed: Vec<Failed>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failed {
    pub id: PluginId,
    /// Its name, as far as a repository tells it.
    pub name: String,
    pub error: Error,
}

/// Something to start with, offered by the first run: a pack, or a language's plugin that no
/// pack on offer brings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stack {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// How many plugins a pack brings; 0 for a plugin.
    pub members: usize,
    /// Needs a license that is not there.
    pub locked: bool,
}

/// The plugins to suggest for a file nothing installed knows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Suggested {
    /// How the plugins name such files: an ending (`.php`) or a file name.
    pub kind: Option<String>,
    pub plugins: Vec<Entry>,
}

/// The extension points whose contributions say which files they are for: what a plugin that
/// brings one of them does is to know the language, or to show the file.
const FILE_POINTS: [&str; 4] = [
    crate::code_blocks::CODE_BLOCK_POINT,
    crate::languages::LANGUAGE_POINT,
    crate::file_editors::FILE_EDITOR_POINT,
    crate::structure::STRUCTURE_POINT,
];

/// The user's list of kinds of files nothing is suggested for.
const NOT_SUGGESTED: &str = "marketplace.notSuggested";

/// How `manifest` names the file `name`, if it knows such files.
fn kind_of(manifest: &Manifest, name: &str) -> Option<String> {
    let payloads = FILE_POINTS
        .iter()
        .filter_map(|point| manifest.extensions.get(*point))
        .flatten();
    payloads.into_iter().find_map(|payload| {
        let of = |key: &str, extension: bool| {
            let names = payload[key].as_array().into_iter().flatten();
            let mut names = names.filter_map(serde_json::Value::as_str);
            names.find(|known| {
                let known = vec![(*known).to_string()];
                let (extensions, filenames) = if extension {
                    (known, Vec::new())
                } else {
                    (Vec::new(), known)
                };
                let language = IdLanguage {
                    extensions,
                    filenames,
                    syntax: IdSyntax::default(),
                };
                language.is_of(Path::new(name))
            })
        };
        let kind = of("filenames", false).or_else(|| of("extensions", true))?;
        Some(kind.to_string())
    })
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
            // An object store whose files may be read but not listed says 403 of a file it does
            // not have, and the next root is asked for to learn whether there is one. Taking it
            // as "none" trusts no more than a 404 does: the root held must still be valid.
            403 if path.ends_with(".root.json") => Ok(None),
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
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryView {
    pub id: String,
    pub name: String,
    pub url: String,
    /// Why its last refresh failed, if it did.
    pub problem: Option<Error>,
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

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketView {
    pub repositories: Vec<RepositoryView>,
    pub revoked: Vec<RevokedView>,
    /// Moved plugins still to install.
    pub moved: usize,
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
    /// Whether it belongs to a paid edition and no license is held to download it with.
    pub locked: bool,
    pub pack: bool,
}

#[derive(Default)]
struct State {
    /// By repository id: the client, and what it was made from (address and root hash).
    clients: BTreeMap<String, (String, RepositoryClient)>,
    problems: BTreeMap<String, Error>,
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
    official: OnceLock<Official>,
    license: OnceLock<LicenseKey>,
    store: OnceLock<Arc<Store>>,
    /// Held while packages are downloaded and staged: they share a folder.
    staging: Mutex<()>,
    /// Held while moved plugins are installed.
    adopting: Mutex<()>,
}

/// Gives the license key held, to download a paid edition's plugins with.
type LicenseKey = Box<dyn Fn() -> Option<String> + Send + Sync>;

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
            official: OnceLock::new(),
            license: OnceLock::new(),
            store: OnceLock::new(),
            staging: Mutex::new(()),
            adopting: Mutex::new(()),
        }
    }

    pub fn set_official(&self, official: Official) {
        let _ = self.official.set(official);
    }

    /// How to have the license key held.
    pub fn set_license(&self, key: impl Fn() -> Option<String> + Send + Sync + 'static) {
        let _ = self.license.set(Box::new(key));
    }

    fn license_key(&self) -> Option<String> {
        self.license.get().and_then(|key| key())
    }

    /// Where packages wait between their download and their review: a folder of the plugin
    /// manager's catalog, for a review to find what a package needs or brings.
    pub fn packages_in(cache: &std::path::Path) -> PathBuf {
        cache.join("packages")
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
        if let Some(official) = self.official.get() {
            found.push(Definition {
                id: OFFICIAL.to_string(),
                name: "DevForge Marketplace".to_string(),
                url: official.url.clone(),
                root: Ok(official.root.clone()),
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
                    state.problems.insert(definition.id.clone(), error);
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
            moved: self.moved().len(),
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

    /// Every version not revoked that this IDE can run, with its repository.
    fn offers(state: &State) -> Vec<(String, Offer)> {
        let environment = environment();
        state
            .clients
            .iter()
            .flat_map(|(repository, (_, client))| {
                client
                    .offers()
                    .into_iter()
                    .map(|offer| (repository.clone(), offer))
            })
            .filter(|(_, offer)| {
                offer.revoked.is_none() && compatible(&offer.manifest, &environment)
            })
            .collect()
    }

    /// Whether `offer` of `repository` needs a license, given whether one is held.
    fn locked(&self, repository: &str, offer: &Offer, licensed: bool) -> bool {
        !licensed
            && repository == OFFICIAL
            && offer.manifest.plugin.edition != Edition::Community
            && self.official.get().is_some_and(|o| o.service.is_some())
    }

    fn entries_locked(&self, state: &State, query: &str, locale: &str) -> Vec<Entry> {
        let licensed = self.license_key().is_some();
        let mut best: BTreeMap<String, (String, Offer)> = BTreeMap::new();
        for (repository, offer) in Self::offers(state) {
            let id = offer.manifest.id().to_string();
            if best
                .get(&id)
                .is_none_or(|(_, known)| offer.version() > known.version())
            {
                best.insert(id, (repository, offer));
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
                    locked: self.locked(&repository, &offer, licensed),
                    pack: offer.manifest.is_pack(),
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

    /// The plugins on offer for the file `name`, when no installed one knows such files and the
    /// user did not turn it off for them.
    pub fn for_file(&self, name: &str, locale: &str) -> Suggested {
        let installed = self.plugins.registry().list();
        if installed
            .iter()
            .any(|r| kind_of(&r.manifest, name).is_some())
        {
            return Suggested::default();
        }
        let state = lock(&self.state);
        let kinds: BTreeMap<String, String> = Self::offers(&state)
            .into_iter()
            .filter_map(|(_, offer)| Some((offer.path.clone(), kind_of(&offer.manifest, name)?)))
            .collect();
        if kinds.is_empty() {
            return Suggested::default();
        }
        let mut plugins = self.entries_locked(&state, "", locale);
        plugins.retain(|entry| entry.installed.is_none() && kinds.contains_key(&entry.path));
        let Some(kind) = plugins.first().map(|entry| kinds[&entry.path].clone()) else {
            return Suggested::default();
        };
        let off = self
            .settings
            .settings()
            .get(NOT_SUGGESTED)
            .unwrap_or_default();
        if off
            .as_array()
            .is_some_and(|off| off.iter().any(|k| *k == *kind))
        {
            return Suggested::default();
        }
        // Those anyone can install first.
        plugins.sort_by_key(|entry| entry.locked);
        Suggested {
            kind: Some(kind),
            plugins,
        }
    }

    /// Whether a plugin, installed or offered, knows files called `name`.
    pub fn knows(&self, name: &str) -> bool {
        let installed = self.plugins.registry().list();
        if installed
            .iter()
            .any(|r| kind_of(&r.manifest, name).is_some())
        {
            return true;
        }
        Self::offers(&lock(&self.state))
            .iter()
            .any(|(_, offer)| kind_of(&offer.manifest, name).is_some())
    }

    /// Downloads the package `path` of `repository`, checks it against the repository's
    /// metadata and stages it for review, as installing from disk does.
    pub fn stage(&self, repository: &str, path: &str, locale: &str) -> Result<PackageInfo> {
        let wanted = self.wanted(repository, path)?;
        let _staging = self
            .staging
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cache = self
            .cache
            .get()
            .cloned()
            .unwrap_or_else(|| std::env::temp_dir().join("devforge-marketplace"));
        let dir = Self::packages_in(&cache);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)
            .map_err(|e| Error::new("marketplace.download-failed").with("reason", e.to_string()))?;
        let staged = self
            .download_all(path, &wanted, &dir, locale)
            .and_then(|receipts| {
                let staged = self.plugins.inspect_from(&package_file(&dir, path), true)?;
                self.count(receipts);
                Ok(staged)
            });
        let _ = std::fs::remove_dir_all(&dir);
        staged
    }

    /// The package `path` of `repository` first, then what it needs, or brings as a pack, that
    /// is not installed, each in the newest version accepted. What no repository offers is left
    /// out: the review tells that it is missing.
    fn wanted(&self, repository: &str, path: &str) -> Result<Vec<Wanted>> {
        let state = lock(&self.state);
        let (_, client) = state.clients.get(repository).ok_or_else(|| {
            Error::new("marketplace.repository-unknown").with("repository", repository)
        })?;
        let first = client.offer(path)?;
        let offers = Self::offers(&state);
        let registry = self.plugins.registry();
        let mut seen = BTreeSet::from([first.manifest.id().clone()]);
        let mut wanted = vec![Wanted {
            repository: repository.to_string(),
            offer: first,
        }];
        let mut next = 0;
        while next < wanted.len() {
            for (id, accepts) in brings(&wanted[next].offer.manifest) {
                if registry.get(&id).is_some() || !seen.insert(id.clone()) {
                    continue;
                }
                let best = offers
                    .iter()
                    .filter(|(_, o)| o.manifest.id() == &id && accepts.matches(o.version()))
                    .max_by(|(_, a), (_, b)| a.version().cmp(b.version()));
                if let Some((repository, offer)) = best {
                    wanted.push(Wanted {
                        repository: repository.clone(),
                        offer: offer.clone(),
                    });
                }
            }
            next += 1;
        }
        Ok(wanted)
    }

    /// Downloads and checks `wanted` into `dir`, a few at a time, telling pages how far the
    /// download of `path` is.
    fn download_all(
        &self,
        path: &str,
        wanted: &[Wanted],
        dir: &std::path::Path,
        locale: &str,
    ) -> Result<Vec<(Receipt, String, u64)>> {
        let key = self.license_key();
        let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let receipts = Mutex::new(Vec::new());
        let failure: Mutex<Option<Error>> = Mutex::new(None);
        let tell = |done: usize| {
            if let Some(windows) = self.windows.get() {
                let progress = json!({ "path": path, "done": done, "total": wanted.len() });
                windows.notify_all(PROGRESS, progress);
            }
        };
        tell(0);
        let work = || {
            while let Some(item) = wanted.get(next.fetch_add(1, Ordering::Relaxed)) {
                if held(&failure).is_some() {
                    return;
                }
                match self.download(item, key.as_deref(), dir) {
                    Ok(receipt) => {
                        held(&receipts).extend(receipt);
                        tell(done.fetch_add(1, Ordering::Relaxed) + 1);
                    }
                    Err(error) => {
                        // Its name, not its id: it is shown to the user.
                        let error = match item.offer.text(locale, "name") {
                            Some(name) if error.code().starts_with("marketplace.") => {
                                error.with("plugin", name)
                            }
                            _ => error,
                        };
                        held(&failure).get_or_insert(error);
                        return;
                    }
                }
            }
        };
        std::thread::scope(|scope| {
            for _ in 0..AT_ONCE.min(wanted.len()) {
                scope.spawn(work);
            }
        });
        match held(&failure).take() {
            Some(error) => Err(error),
            None => Ok(std::mem::take(&mut *held(&receipts))),
        }
    }

    /// Downloads one package, checks it and writes it to `dir`.
    fn download(
        &self,
        Wanted { repository, offer }: &Wanted,
        key: Option<&str>,
        dir: &std::path::Path,
    ) -> Result<Option<(Receipt, String, u64)>> {
        let service = self
            .official
            .get()
            .filter(|_| repository == OFFICIAL)
            .and_then(|official| official.service.as_ref());
        let client_of = |state: &State, check: &dyn Fn(&RepositoryClient) -> Result<Vec<u8>>| {
            let (_, client) = state.clients.get(repository).ok_or_else(|| {
                Error::new("marketplace.repository-unknown").with("repository", repository.clone())
            })?;
            check(client)
        };
        let (bytes, receipt) = match service {
            Some(service) => {
                // Pages may ask for the state meanwhile.
                let (bytes, receipt) =
                    service.download(&self.downloads.downloader()?, offer, key)?;
                client_of(&lock(&self.state), &|client| {
                    client.check_package(&offer.path, &bytes)?;
                    Ok(Vec::new())
                })?;
                (bytes, receipt)
            }
            None => {
                let bytes = client_of(&lock(&self.state), &|client| {
                    client.fetch_package(&offer.path)
                })?;
                (bytes, None)
            }
        };
        std::fs::write(package_file(dir, &offer.path), &bytes)
            .map_err(|e| Error::new("marketplace.download-failed").with("reason", e.to_string()))?;
        let size = bytes.len() as u64;
        Ok(receipt.map(|receipt| (receipt, format!("{:x}", Sha256::digest(&bytes)), size)))
    }

    /// Tells the service, in the background, which downloads arrived. Not worth telling the
    /// user about when it fails: only the count is short by one.
    fn count(&self, receipts: Vec<(Receipt, String, u64)>) {
        let Some(service) = self.official.get().and_then(|o| o.service.clone()) else {
            return;
        };
        if receipts.is_empty() {
            return;
        }
        let downloads = Arc::clone(&self.downloads);
        std::thread::spawn(move || {
            for (receipt, sha256, size) in receipts {
                let told = downloads
                    .downloader()
                    .and_then(|d| service.complete(&d, &receipt, &sha256, size));
                if let Err(error) = told {
                    tracing::info!(code = error.code(), %error, "a download was not counted");
                }
            }
        });
    }

    /// Installs the plugins `ids` with what they need, one after the other; those installed
    /// already are left alone.
    pub fn install_all(&self, ids: &[PluginId], locale: &str) -> Installed {
        let mut done = Installed::default();
        for id in ids {
            if self.plugins.registry().get(id).is_some() {
                continue;
            }
            let entry = self
                .entries("", locale)
                .into_iter()
                .find(|entry| entry.id == id.as_str());
            let name = entry
                .as_ref()
                .map_or_else(|| id.to_string(), |entry| entry.name.clone());
            let installed = entry
                .ok_or_else(|| Error::new("marketplace.plugin-unknown").with("plugin", id.as_str()))
                .and_then(|entry| self.install_one(&entry, locale));
            match installed {
                Ok(()) => done.installed.push(id.clone()),
                Err(error) => {
                    tracing::warn!(code = error.code(), %error, plugin = id.as_str(), "a plugin was not installed");
                    done.failed.push(Failed {
                        id: id.clone(),
                        name,
                        error,
                    });
                }
            }
        }
        done
    }

    fn install_one(&self, entry: &Entry, locale: &str) -> Result<()> {
        let staged = self.stage(&entry.repository, &entry.path, locale)?;
        let missing = staged.pack.map(|pack| pack.missing).unwrap_or_default();
        if !missing.is_empty() {
            let _ = self.plugins.discard(&staged.token);
            let missing: Vec<&str> = missing.iter().map(PluginId::as_str).collect();
            return Err(Error::new("marketplace.members-missing")
                .with("plugin", entry.name.clone())
                .with("missing", missing.join(", ")));
        }
        self.plugins
            .install(&staged.token, &BTreeSet::new())
            .map(drop)
    }

    /// What the first run offers: the packs, then the languages no pack on offer brings.
    pub fn stacks(&self, locale: &str) -> Vec<Stack> {
        let state = lock(&self.state);
        let entries = self.entries_locked(&state, "", locale);
        let offers = Self::offers(&state);
        let members: BTreeMap<String, Vec<PluginId>> = offers
            .into_iter()
            .filter_map(|(_, offer)| {
                let members = offer.manifest.pack.as_ref()?.members.iter();
                Some((offer.path.clone(), members.map(|m| m.id.clone()).collect()))
            })
            .collect();
        let in_a_pack: BTreeSet<&str> = members.values().flatten().map(PluginId::as_str).collect();
        let (packs, others): (Vec<&Entry>, Vec<&Entry>) = entries
            .iter()
            .filter(|entry| entry.installed.is_none())
            .partition(|entry| entry.pack);
        let languages = others.into_iter().filter(|entry| {
            entry.category.as_deref() == Some("language") && !in_a_pack.contains(entry.id.as_str())
        });
        packs
            .into_iter()
            .chain(languages)
            .map(|entry| Stack {
                id: entry.id.clone(),
                name: entry.name.clone(),
                description: entry.description.clone(),
                members: members.get(&entry.path).map_or(0, Vec::len),
                locked: entry.locked,
            })
            .collect()
    }

    /// Remembers which plugins `moved` out of the application. Who had them (`existing`: this is
    /// no first run) gets those not here installed once a repository offers them.
    pub fn adopt(&self, store: Arc<Store>, moved: &[PluginId], existing: bool) -> Result<()> {
        store.migrate(NAMESPACE, MIGRATIONS)?;
        store.with(|db| {
            for id in moved {
                let here = self.plugins.registry().get(id).is_some();
                db.execute(
                    "INSERT OR IGNORE INTO marketplace_moved (plugin, done) VALUES (?1, ?2)",
                    params![id.as_str(), here || !existing],
                )
                .map_err(|e| sql_error(&e))?;
            }
            Ok(())
        })?;
        let _ = self.store.set(store);
        Ok(())
    }

    /// The moved plugins still to install.
    fn moved(&self) -> Vec<PluginId> {
        let Some(store) = self.store.get() else {
            return Vec::new();
        };
        let read = store.with(|db| {
            let mut statement = db
                .prepare("SELECT plugin FROM marketplace_moved WHERE done = 0 ORDER BY plugin")
                .map_err(|e| sql_error(&e))?;
            let rows = statement
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| sql_error(&e))?;
            rows.collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|e| sql_error(&e))
        });
        match read {
            Ok(ids) => ids
                .iter()
                .filter_map(|id| PluginId::parse(id).ok())
                .collect(),
            Err(error) => {
                tracing::warn!(code = error.code(), %error, "the moved plugins are unreadable");
                Vec::new()
            }
        }
    }

    /// Installs the moved plugins on offer that need no license that is missing.
    pub fn install_moved(&self) {
        let Ok(_adopting) = self.adopting.try_lock() else {
            return;
        };
        let locked: BTreeMap<String, bool> = self
            .entries("", "en")
            .into_iter()
            .map(|entry| (entry.id, entry.locked))
            .collect();
        let ready: Vec<PluginId> = self
            .moved()
            .into_iter()
            .filter(|id| locked.get(id.as_str()) == Some(&false))
            .collect();
        if ready.is_empty() {
            return;
        }
        let tell = |what: serde_json::Value| {
            if let Some(windows) = self.windows.get() {
                windows.notify_all(ADOPTING, what);
            }
        };
        tell(json!({ "state": "started", "count": ready.len() }));
        let done = self.install_all(&ready, "en");
        if let Some(store) = self.store.get() {
            let kept = store.with(|db| {
                for id in &ready {
                    if self.plugins.registry().get(id).is_some() {
                        db.execute(
                            "UPDATE marketplace_moved SET done = 1 WHERE plugin = ?1",
                            params![id.as_str()],
                        )
                        .map_err(|e| sql_error(&e))?;
                    }
                }
                Ok(())
            });
            if let Err(error) = kept {
                tracing::warn!(code = error.code(), %error, "installed moved plugins were not noted");
            }
        }
        tell(
            json!({ "state": "finished", "installed": done.installed.len(), "failed": done.failed }),
        );
        if let Some(windows) = self.windows.get() {
            windows.notify_all(CHANGED, json!(self.view()));
        }
    }

    /// The license changed: what is locked did, and moved plugins may be had now.
    pub fn license_changed(self: &Arc<Self>) {
        if let Some(windows) = self.windows.get() {
            windows.notify_all(CHANGED, json!(self.view()));
        }
        let this = Arc::clone(self);
        std::thread::spawn(move || this.install_moved());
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
                    marketplace.install_moved();
                    let waiting = !marketplace.moved().is_empty();
                    drop(marketplace);
                    std::thread::sleep(if waiting { SOON } else { EVERY });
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
        router.request("marketplace/forFile", move |params, _context| {
            let ForFileParams { name, locale } = from_value(params)?;
            to_value(&this.for_file(&name, &locale))
        })?;
        let this = Arc::clone(self);
        router.request("marketplace/install", move |params, _context| {
            let InstallParams {
                repository,
                path,
                locale,
            } = from_value(params)?;
            to_value(&this.stage(&repository, &path, &locale)?)
        })?;
        let this = Arc::clone(self);
        router.request("marketplace/installAll", move |params, _context| {
            let InstallAllParams { ids, locale } = from_value(params)?;
            to_value(&this.install_all(&ids, &locale))
        })?;
        let this = Arc::clone(self);
        router.request("marketplace/stacks", move |params, _context| {
            let ListParams { locale, .. } = from_value(params)?;
            let mut view = this.view();
            // Also after a failure: asking again is trying again.
            if !view.refreshed || view.repositories.iter().any(|r| r.problem.is_some()) {
                view = this.refresh();
            }
            let problem = view.repositories.into_iter().find_map(|r| r.problem);
            Ok(json!({ "stacks": this.stacks(&locale), "problem": problem }))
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
struct ForFileParams {
    name: String,
    #[serde(default = "english")]
    locale: String,
}

#[derive(Deserialize)]
struct InstallAllParams {
    ids: Vec<PluginId>,
    #[serde(default = "english")]
    locale: String,
}

/// Where the package `path` waits in `dir`.
fn package_file(dir: &std::path::Path, path: &str) -> PathBuf {
    dir.join(format!("{:x}.dfp", Sha256::digest(path.as_bytes())))
}

fn held<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What comes with `manifest`: the plugins it needs, and a pack's members.
fn brings(manifest: &Manifest) -> Vec<(PluginId, VersionReq)> {
    let needs = manifest
        .dependencies
        .iter()
        .map(|(id, accepts)| (id.clone(), accepts.clone()));
    let members = manifest
        .pack
        .iter()
        .flat_map(|pack| pack.members.iter())
        .map(|member| (member.id.clone(), member.version.clone()));
    needs.chain(members).collect()
}

#[derive(Deserialize)]
struct InstallParams {
    repository: String,
    path: String,
    #[serde(default = "english")]
    locale: String,
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
#[path = "marketplace_test.rs"]
mod tests;
