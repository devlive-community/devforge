//! The desktop's core without its windows, for trying plugins against the real host: plugins
//! run as they do in the application, and a test asks what a window's page would.
//!
//! Everything is kept under one folder and secrets stay in memory, so nothing of the user's is
//! read or changed. Built only with the feature `headless`, which the application never has.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_base::{Error, Result};
use devforge_plugin_manager::{DisabledList, EntitlementProvider, LicenseInfo, Origin, PluginDirs};
use devforge_plugin_manifest::Edition;
use devforge_protocol::{Client, INITIALIZE, Message, in_proc_pair, serve};
use devforge_settings::MemorySecretStore;
use devforge_store::Store;
use serde_json::{Value, json};

use crate::i18n::{self, Translations};
use crate::marketplace::Marketplace;
pub use crate::marketplace::Official;
pub use crate::marketplace_service::Service;
use crate::projects::{ProjectInfo, Projects, Shell};
use crate::recent::RecentProjects;
use crate::settings::SettingsService;
use crate::{Core, LicenseActivation, Step, Workbench};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// A shell with nobody at it: it knows which project a window shows, and refuses the rest.
#[derive(Debug, Default)]
struct NoShell {
    projects: Mutex<HashMap<String, PathBuf>>,
    /// Where files are saved when a dialog asks; `None` cancels every dialog.
    saves: Mutex<Option<PathBuf>>,
    /// The file saved last, which is the one chosen next.
    saved: Mutex<Option<PathBuf>>,
}

fn unavailable() -> Error {
    Error::new("shell.unavailable")
}

impl Shell for NoShell {
    fn pick_folder(&self) -> Option<PathBuf> {
        lock(&self.saves).clone()
    }

    fn pick_file(&self, _directory: Option<&Path>) -> Option<PathBuf> {
        lock(&self.saved).clone()
    }

    fn save_file(&self, name: &str) -> Option<PathBuf> {
        let path = lock(&self.saves).as_ref()?.join(name);
        *lock(&self.saved) = Some(path.clone());
        Some(path)
    }

    fn show_project(&self, _project: &ProjectInfo) -> Result<()> {
        Err(unavailable())
    }

    fn project_of(&self, window: &str) -> Option<PathBuf> {
        lock(&self.projects).get(window).cloned()
    }

    fn close_window(&self, _window: &str) -> Result<()> {
        Err(unavailable())
    }

    fn quit(&self) {}

    fn open_url(&self, _url: &str) -> Result<()> {
        Err(unavailable())
    }

    fn reveal(&self, _path: &Path) -> Result<()> {
        Err(unavailable())
    }

    fn trash(&self, _paths: &[PathBuf]) -> Result<()> {
        Err(unavailable())
    }
}

/// An Ultimate license with this key; whether it is good is up to the download service.
struct Held(String);

impl EntitlementProvider for Held {
    fn edition(&self) -> Edition {
        Edition::Ultimate
    }

    fn is_entitled(&self, _feature: &str) -> bool {
        true
    }

    fn license(&self) -> LicenseInfo {
        LicenseInfo {
            edition: Edition::Ultimate,
            licensee: None,
            expires_ms: None,
        }
    }
}

impl LicenseActivation for Held {
    fn entitlements(&self) -> Arc<dyn EntitlementProvider> {
        Arc::new(Self(self.0.clone()))
    }

    fn download_key(&self) -> Option<String> {
        Some(self.0.clone())
    }

    fn steps(&self) -> Vec<Step> {
        Vec::new()
    }

    fn call(&self, _method: &str, _params: &Value) -> Result<Value> {
        Err(unavailable())
    }
}

/// A running core without windows.
#[derive(Debug)]
pub struct Headless {
    core: Arc<Core>,
    shell: Arc<NoShell>,
}

impl Headless {
    /// Starts the core with the user's `settings` (`{"ai.roles": …}`) and the plugin packages in
    /// each folder of `plugins` (`<folder>/<plugin id>/`), keeping everything under `home`.
    /// Also gives the plugins that were not loaded, and why.
    pub fn start(home: &Path, plugins: &[PathBuf], settings: &Value) -> Result<(Self, Vec<Error>)> {
        let failed = |e: std::io::Error| Error::new("headless.home").with("reason", e.to_string());
        std::fs::create_dir_all(home).map_err(failed)?;
        let file = home.join("settings.json");
        std::fs::write(&file, settings.to_string()).map_err(failed)?;
        let store = Arc::new(Store::open(&home.join("app.db"))?);
        let shell = Arc::new(NoShell::default());
        let core = Core::with_secrets(
            Translations::new(vec!["en".into()])?,
            Workbench::new(),
            Projects::new(
                RecentProjects::new(Arc::clone(&store), None)?,
                Arc::clone(&shell) as Arc<dyn Shell>,
            ),
            SettingsService::new(&devforge_base::PluginId::parse(i18n::PLATFORM)?, Some(file))?,
            store,
            Arc::new(MemorySecretStore::new()),
        )?;
        core.plugins().set_cache_root(home.join("plugin-cache"));
        core.plugins().set_data_root(home.join("plugin-data"));
        core.indexing().set_root(home.join("index"));
        let market = home.join("marketplace");
        core.plugins()
            .set_catalog(vec![Marketplace::packages_in(&market)]);
        core.marketplace().set_cache(market);
        core.scratches().set_dir(home.join("scratches"));
        core.ai_egress().set_personal(crate::ai_personal::Defaults {
            own: Some(home.join("agent")),
            home: None,
        });
        core.use_resources(home.join("resources"))?;
        let mut roots: Vec<_> = plugins
            .iter()
            .map(|folder| (PluginDirs::new(folder.clone()), Origin::Bundled))
            .collect();
        roots.push((PluginDirs::new(home.join("plugins")), Origin::User));
        let problems = core.load_plugins(&roots, &DisabledList::default());
        let core = Arc::new(core);
        Ok((Self { core, shell }, problems))
    }

    pub fn core(&self) -> &Arc<Core> {
        &self.core
    }

    /// Answers the dialogs that ask for a file as a user would who saves each in `folder`, and
    /// then chooses the one saved last, and those that ask for a folder with `folder`. Without
    /// this they are cancelled.
    pub fn save_files_in(&self, folder: &Path) {
        *lock(&self.shell.saves) = Some(folder.to_path_buf());
    }

    /// Reads the marketplace `official`, with the license key `license` held.
    pub fn use_marketplace(&self, official: Official, license: Option<String>) {
        if let Some(key) = license {
            self.core.licensing().set_activation(Arc::new(Held(key)));
        }
        self.core.marketplace().set_official(official);
        self.core.marketplace().start();
    }

    /// A window labelled `label` showing `project`; what the core tells it unasked goes to
    /// `heard`.
    pub fn window(
        &self,
        label: &str,
        project: &Path,
        heard: impl Fn(&str, &Value) + Send + 'static,
    ) -> Result<Window> {
        lock(&self.shell.projects).insert(label.to_string(), project.to_path_buf());
        let (page, host) = in_proc_pair();
        let (session, router) = self.core.session(label, &host);
        serve(host, session, router);
        let client = Client::new(
            page,
            Box::new(move |message| {
                if let Message::Notification { method, params } = message {
                    heard(&method, &params);
                }
            }),
        );
        client.request(
            INITIALIZE,
            json!({
                "protocolVersion": "1.0",
                "clientName": "headless",
                "clientVersion": env!("CARGO_PKG_VERSION"),
                "locale": "en",
            }),
            None,
        )?;
        Ok(Window { client })
    }
}

/// A window's end of its session with the core.
#[derive(Debug)]
pub struct Window {
    client: Client,
}

impl Window {
    /// Asks the core what the window's page would.
    pub fn request(&self, method: &str, params: Value) -> Result<Value> {
        self.client.request(method, params, None)
    }

    /// Asks `plugin`'s code, as its UI modules do.
    pub fn plugin(&self, plugin: &str, method: &str, params: Value) -> Result<Value> {
        self.request(
            "pluginBackend/call",
            json!({ "plugin": plugin, "method": method, "params": params }),
        )
    }
}

#[path = "headless_site.rs"]
pub mod site;

#[cfg(test)]
#[path = "headless_test.rs"]
mod tests;
