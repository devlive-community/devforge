//! The core side of a desktop session. The core runs in this process (InProc transport);
//! its services are added to the router as the shell grows.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use devforge_base::{Error, Result};
use devforge_plugin_manager::{DisabledList, Origin, PluginDirs};
use devforge_plugin_manifest::ProcessGrant;
use devforge_protocol::{Endpoint, Router, Session};
use serde::Serialize;
use serde_json::Value;

use crate::decorations::Decorations;
use crate::documents::Documents;
use crate::files_provider::{FILES_PROVIDER, ProjectFiles};
use crate::find_in_files::FindInFiles;
use crate::grammars::Grammars;
use crate::i18n::Translations;
use crate::menus::Menus;
use crate::plugin_files::PluginFiles;
use crate::plugins::{Plugins, Targets};
use crate::projects::Projects;
use crate::pty::{Ptys, ShellCommand};
use crate::search::Search;
use crate::sessions::Windows;
use crate::settings::SettingsService;
use crate::views::{ViewProvider, Views};
use crate::workbench::Workbench;

/// What `app/info` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub os: String,
    pub arch: String,
}

impl AppInfo {
    pub fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
        }
    }
}

static SESSIONS: AtomicU64 = AtomicU64::new(0);

/// The services every session shares.
#[derive(Debug)]
pub struct Core {
    translations: Arc<Translations>,
    workbench: Arc<Workbench>,
    projects: Arc<Projects>,
    documents: Arc<Documents>,
    decorations: Arc<Decorations>,
    windows: Arc<Windows>,
    menus: Arc<Menus>,
    plugins: Arc<Plugins>,
    grammars: Arc<Grammars>,
    views: Arc<Views>,
    files: Arc<PluginFiles>,
    project_files: Arc<ProjectFiles>,
    settings: Arc<SettingsService>,
    search: Arc<Search>,
    find_in_files: Arc<FindInFiles>,
    ptys: Arc<Ptys>,
}

impl Core {
    pub fn new(
        translations: Translations,
        workbench: Workbench,
        projects: Projects,
        settings: SettingsService,
    ) -> Result<Self> {
        let settings = Arc::new(settings);
        let translations = Arc::new(translations);
        let projects = Arc::new(projects);
        let documents = Arc::new(Documents::new()?);
        let decorations = Arc::new(Decorations::new());
        let forget = Arc::clone(&decorations);
        documents.on_closed(move |id| forget.forget(id));
        let windows: Arc<Windows> = Arc::default();
        let menus = Arc::new(Menus::new(
            Arc::clone(&translations),
            Arc::clone(&projects),
            Arc::clone(&documents),
            Arc::clone(&windows),
        )?);
        // Menu texts follow the language.
        let weak = Arc::downgrade(&menus);
        translations.observe(move || {
            if let Some(menus) = weak.upgrade() {
                menus.changed();
            }
        });
        let workbench = Arc::new(workbench);
        let grammars = Arc::new(Grammars::new());
        let views = Arc::new(Views::new());
        let weak_views = Arc::downgrade(&views);
        // Search is made later; file changes reach it once it exists.
        let search_slot: Arc<OnceLock<std::sync::Weak<Search>>> = Arc::default();
        let changed_search = Arc::clone(&search_slot);
        let project_files = Arc::new(ProjectFiles::new(Arc::clone(projects.shell()), move || {
            if let Some(views) = weak_views.upgrade() {
                views.provider_changed(FILES_PROVIDER);
            }
            if let Some(search) = changed_search.get().and_then(std::sync::Weak::upgrade) {
                search.invalidate();
            }
        }));
        views.add_provider(
            FILES_PROVIDER,
            Arc::clone(&project_files) as Arc<dyn ViewProvider>,
        );
        let files = Arc::new(PluginFiles::new());
        let plugins = Arc::new(Plugins::new(Targets {
            translations: Arc::clone(&translations),
            menus: Arc::clone(menus.registry()),
            workbench: Arc::clone(&workbench),
            grammars: Arc::clone(&grammars),
            views: Arc::clone(&views),
            files: Arc::clone(&files),
            settings: Arc::clone(&settings),
        }));
        plugins.set_shell(Arc::clone(projects.shell()));
        let search = Arc::new(Search::new(
            Arc::clone(projects.shell()),
            Arc::clone(&menus),
            Arc::clone(&settings),
            Arc::clone(&translations),
        ));
        let _ = search_slot.set(Arc::downgrade(&search));
        let find_in_files = Arc::new(FindInFiles::new(
            Arc::clone(&search),
            Arc::clone(&documents),
        ));
        // The user's shell, for plugins granted `process = ["@shell"]`.
        let granting = Arc::downgrade(&plugins);
        let ptys = Arc::new(Ptys::new(
            Arc::clone(projects.shell()),
            ShellCommand::user_default(),
            Arc::new(move |plugin| {
                granting.upgrade().is_some_and(|plugins| {
                    plugins
                        .capabilities(plugin)
                        .process
                        .contains(&ProcessGrant::Shell)
                })
            }),
        ));
        let withdrawn = Arc::downgrade(&ptys);
        plugins.observe(move || {
            if let Some(ptys) = withdrawn.upgrade() {
                ptys.plugins_changed();
            }
        });
        // Menus show plugins' actions; refresh them whenever plugins change.
        let weak_menus = Arc::downgrade(&menus);
        plugins.observe(move || {
            if let Some(menus) = weak_menus.upgrade() {
                menus.changed();
            }
        });
        Ok(Self {
            translations,
            workbench,
            projects,
            documents,
            decorations,
            windows,
            menus,
            plugins,
            grammars,
            views,
            files,
            project_files,
            settings,
            search,
            find_in_files,
            ptys,
        })
    }

    pub fn documents(&self) -> &Arc<Documents> {
        &self.documents
    }

    pub fn decorations(&self) -> &Arc<Decorations> {
        &self.decorations
    }

    /// Files plugins hand to the page.
    pub fn plugin_files(&self) -> &Arc<PluginFiles> {
        &self.files
    }

    pub fn settings(&self) -> &Arc<SettingsService> {
        &self.settings
    }

    pub fn plugins(&self) -> &Arc<Plugins> {
        &self.plugins
    }

    /// Loads the installed plugins (see [`Plugins::load`]) and refreshes the menus.
    pub fn load_plugins(
        &self,
        roots: &[(PluginDirs, Origin)],
        disabled: &DisabledList,
    ) -> Vec<Error> {
        let problems = self.plugins.load(roots, disabled);
        self.menus.changed();
        problems
    }

    pub fn menus(&self) -> &Arc<Menus> {
        &self.menus
    }

    pub fn projects(&self) -> &Projects {
        &self.projects
    }

    /// Forgets what the core kept for a window that closed.
    pub fn window_closed(&self, window: &str) {
        self.workbench.forget(window);
        self.documents.window_closed(window);
        self.windows.remove(window);
        self.project_files.window_closed(window);
        self.ptys.window_closed(window);
    }

    pub fn translations(&self) -> &Translations {
        &self.translations
    }

    pub fn workbench(&self) -> &Workbench {
        &self.workbench
    }

    /// A new session for `window` and the methods it serves; `endpoint` is the core's end of
    /// it, for what the core sends unasked.
    pub fn session(&self, window: &str, endpoint: &Endpoint) -> (Session, Router) {
        let id = SESSIONS.fetch_add(1, Ordering::Relaxed) + 1;
        let session = Session::new(
            &format!("desktop-{id}"),
            env!("CARGO_PKG_VERSION"),
            Vec::<String>::new(),
        );
        self.translations.listen(endpoint.clone());
        self.workbench.listen(endpoint.clone());
        self.projects.listen(endpoint.clone());
        self.menus.listen(endpoint.clone());
        self.documents.listen(endpoint.clone());
        self.decorations.listen(endpoint.clone());
        self.views.listen(endpoint.clone());
        self.settings.listen(endpoint.clone());
        self.plugins.listen(endpoint.clone());
        self.windows.register(window, endpoint.clone());
        (
            session,
            self.router(window)
                .expect("the built-in methods are valid and distinct"),
        )
    }

    fn router(&self, window: &str) -> Result<Router> {
        let mut router = Router::new();
        router.request("app/info", |_params, _context| {
            Ok(serde_json::to_value(AppInfo::current()).unwrap_or(Value::Null))
        })?;
        self.translations.serve(&mut router)?;
        self.workbench.serve(window, &mut router)?;
        self.projects.serve(&mut router)?;
        self.menus.serve(window, &mut router)?;
        self.documents.serve(window, &mut router)?;
        self.decorations.serve(&mut router)?;
        self.plugins.serve(&mut router)?;
        self.grammars.serve(&mut router)?;
        self.views.serve(window, &mut router)?;
        self.settings.serve(&mut router)?;
        self.search.serve(window, &mut router)?;
        self.find_in_files.serve(window, &mut router)?;
        self.ptys.serve(window, &mut router)?;
        Ok(router)
    }
}

#[cfg(test)]
#[path = "core_test.rs"]
mod tests;
