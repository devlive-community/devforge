//! Starts the core with what the application keeps and ships, whether windows show it here or a
//! link carries it to another computer.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_base::{PluginId, Result};
use devforge_plugin_manager::{DisabledList, Origin, PluginDirs};
use devforge_settings::SecretStore;
use devforge_store::Store;

use crate::marketplace::{Marketplace, Official};
use crate::projects::{Projects, Shell};
use crate::recent::RecentProjects;
use crate::settings::SettingsService;
use crate::{Core, Translations, Workbench, i18n, shared_indexes};

/// Where the application keeps its things: a folder `devforge` in each. One the system does not
/// tell is `None`, and what belongs there is not kept.
#[derive(Debug, Clone, Default)]
pub struct Folders {
    /// Settings, the shortcuts and the application database.
    pub config: Option<PathBuf>,
    /// The user's plugins, and what plugins keep.
    pub data: Option<PathBuf>,
    /// What can be made again.
    pub cache: Option<PathBuf>,
    pub home: Option<PathBuf>,
    /// What the application is shipped with.
    pub resources: Option<PathBuf>,
}

/// What the application is, and the languages its user prefers.
#[derive(Debug)]
pub struct Application<'a> {
    pub version: &'a str,
    pub locales: Vec<String>,
    /// It does one thing and ends, maybe beside a running application with the same folders:
    /// nothing is started, looked for, or downloaded by itself.
    pub brief: bool,
}

/// The application database, in memory when it cannot be opened.
pub fn open_store(folders: &Folders) -> Result<Arc<Store>> {
    let store = match &folders.config {
        Some(config) => {
            Store::open(&config.join("devforge").join("app.db")).unwrap_or_else(|error| {
                tracing::error!(code = error.code(), %error, "the application database is unavailable");
                Store::in_memory().expect("an in-memory database always opens")
            })
        }
        None => Store::in_memory()?,
    };
    Ok(Arc::new(store))
}

/// Deletes, in the background, the indexes kept in the data folder `data` before they moved
/// to the cache folder.
fn remove_moved_caches(data: &Path) {
    let moved: Vec<PathBuf> = ["index", shared_indexes::SHARED_DIR]
        .iter()
        .map(|name| data.join(name))
        .filter(|dir| dir.is_dir())
        .collect();
    if moved.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for dir in moved {
            if let Err(error) = std::fs::remove_dir_all(&dir) {
                tracing::warn!(%error, path = %dir.display(), "an old index folder was not removed");
            }
        }
    });
}

/// The plugins that used to ship in the folder `shipped` and are now downloaded: the ids in its
/// `moved*.json` files, which `cargo xtask bundle-plugins --base` writes.
fn moved_plugins(shipped: &Path) -> Vec<PluginId> {
    let Ok(listing) = std::fs::read_dir(shipped) else {
        return Vec::new();
    };
    listing
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            name.starts_with("moved") && name.ends_with(".json")
        })
        .filter_map(|entry| std::fs::read(entry.path()).ok())
        .filter_map(|text| serde_json::from_slice::<Vec<PluginId>>(&text).ok())
        .flatten()
        .collect()
}

/// The core with the language packs and plugins shipped with the application and those the user
/// installed.
pub fn start_core(
    folders: &Folders,
    Application {
        version,
        locales,
        brief,
    }: Application<'_>,
    store: Arc<Store>,
    shell: Arc<dyn Shell>,
    secrets: Arc<dyn SecretStore>,
) -> Result<Core> {
    let kept = Arc::clone(&store);
    let own = |folder: &Option<PathBuf>| folder.as_ref().map(|dir| dir.join("devforge"));
    let (config, data, cache) = (
        own(&folders.config),
        own(&folders.data),
        own(&folders.cache),
    );
    let core = Core::with_secrets(
        Translations::new(locales)?,
        Workbench::new(),
        Projects::new(
            RecentProjects::new(Arc::clone(&store), folders.home.clone())?,
            shell,
        ),
        SettingsService::new(
            &PluginId::parse(i18n::PLATFORM)?,
            config.as_ref().map(|dir| dir.join("settings.json")),
        )?,
        store,
        secrets,
    )?;
    core.ai_egress().set_personal(crate::ai_personal::Defaults {
        own: config.as_ref().map(|dir| dir.join("agent")),
        home: folders.home.clone(),
    });
    // The newest copy of a plugin is used. Of equal ones it is the user's, but while DevForge
    // itself is developed the one just built.
    let mut roots = Vec::new();
    if let Some(data) = &folders.data {
        roots.push((PluginDirs::under(data), Origin::User));
    }
    if let Some(resources) = &folders.resources {
        roots.push((PluginDirs::new(resources.join("plugins")), Origin::Bundled));
    }
    if cfg!(debug_assertions) {
        roots.reverse();
    }
    let disabled = match roots.iter().find(|(_, origin)| *origin == Origin::User) {
        Some((dirs, _)) => DisabledList::load(dirs.disabled_list()).unwrap_or_else(|error| {
            tracing::warn!(code = error.code(), %error, "the disabled plugin list is unreadable");
            DisabledList::default()
        }),
        None => DisabledList::default(),
    };
    // Packages to install from: shipped with the application, and the user's own.
    let catalog = [&data, &folders.resources]
        .into_iter()
        .flatten()
        .map(|dir| dir.join("plugin-catalog"))
        // And those just downloaded, for a review to find what comes with a package.
        .chain(
            cache
                .iter()
                .map(|dir| Marketplace::packages_in(&dir.join("marketplace"))),
        )
        .collect();
    core.plugins().set_catalog(catalog);
    // What can be made again (indexes, plugins' caches) goes to the system's cache folder,
    // which backups and cleaners treat as such.
    if let Some(cache) = cache {
        core.plugins().set_cache_root(cache.join("plugin-cache"));
        core.indexing().set_root(cache.join("index"));
        core.ai_meaning().set_dir(cache.join("meaning"));
        core.marketplace().set_cache(cache.join("marketplace"));
        core.updater().set_cache(cache.join("updates"));
        core.declared_indexes()
            .shared()
            .set_dir(cache.join(shared_indexes::SHARED_DIR));
    }
    core.telemetry().set_meta(devforge_telemetry::Meta::current(
        version,
        &core.translations().state().locale,
    ));
    if let Some(data) = data {
        core.telemetry().set_dir(data.join("telemetry"));
        remove_moved_caches(&data);
        core.plugins().set_data_root(data.join("plugin-data"));
        core.language_servers()
            .set_shadow_log(Arc::new(devforge_shadow::Log::new(data.join("shadow"))));
        core.scratches().set_dir(data.join("scratches"));
        if let Err(error) = core.use_resources(data.join("resources")) {
            tracing::warn!(%error, "plugin resources are unavailable");
        }
    }
    if brief {
        core.plugins().set_brief();
    }
    let loading = std::time::Instant::now();
    for problem in core.load_plugins(&roots, &disabled) {
        tracing::warn!(code = problem.code(), %problem, "a plugin was not loaded");
    }
    if let Some(official) = Official::built_in() {
        core.marketplace().set_official(official);
    }
    let moved = folders
        .resources
        .as_ref()
        .map(|dir| moved_plugins(&dir.join("plugins")))
        .unwrap_or_default();
    if !brief
        && let Err(error) = core
            .marketplace()
            .adopt(kept, &moved, !core.onboarding().pending())
    {
        tracing::warn!(code = error.code(), %error, "plugins that moved out of the application are not followed");
    }
    core.telemetry().recorder().time(
        "startup.plugins",
        u64::try_from(loading.elapsed().as_millis()).unwrap_or(u64::MAX),
    );
    if !brief {
        core.telemetry().start();
        core.marketplace().start();
    }
    if let Some(config) = &config {
        core.themes().load_own(config.join("themes"));
    }
    if let Some(config) = config
        && let Err(error) = core.menus().load_keymap(config.join("keymap.json"))
    {
        tracing::warn!(code = error.code(), %error, "the keymap is unreadable");
    }
    // Once all settings and shortcuts are there: what is not would seem to be removed.
    if !brief && let Err(error) = core.settings_sync().watch() {
        tracing::warn!(code = error.code(), %error, "settings are not shared");
    }
    Ok(core)
}
