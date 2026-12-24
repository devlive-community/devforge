//! The DevForge desktop shell: Tauri windows around the web front end, a welcome window while
//! no project is open and one window per project. The shell owns the windows and their chrome
//! only; everything the IDE does reaches the core through the DevForge
//! Protocol.

mod accounts;
mod acp;
mod ai_acp;
mod ai_agent;
mod ai_chat;
mod ai_context;
mod ai_edit;
mod ai_egress;
#[cfg(test)]
mod ai_eval;
mod ai_ide_tools;
mod ai_mcp;
mod ai_paths;
mod ai_plugin_tools;
mod ai_providers;
mod ai_tools;
mod annotations;
mod backends;
mod bridge;
mod capability_routes;
mod change_trackers;
mod console_filters;
mod core;
mod coverage;
mod debugger;
mod declared_indexes;
mod decorations;
mod documents;
mod downloads;
mod execution_targets;
mod executions;
mod file_checkers;
mod file_decorations;
mod file_systems;
mod file_templates;
mod files;
mod find_in_files;
mod formatters;
mod fuzzy;
mod generators;
mod grammars;
#[cfg(any(test, feature = "headless"))]
pub mod headless;
mod hot_exit;
mod i18n;
mod indexing;
mod injection;
mod inline_completions;
mod inspection;
mod keymaps;
mod language_servers;
mod language_services;
mod languages;
mod licensing;
mod markers;
mod marketplace;
mod mcp;
mod menus;
mod native_menu;
mod new_projects;
mod onboarding;
mod plugin_files;
mod plugin_network;
mod plugin_notices;
mod plugin_resources;
mod plugins;
mod project_scan;
mod project_watch;
mod projects;
mod quit;
mod recent;
mod refactorings;
mod run_addresses;
mod run_configurations;
mod run_history;
mod scratches;
mod search;
mod sessions;
mod settings;
mod shared_indexes;
mod structure;
mod stub_indexes;
mod symbols;
mod tasks;
mod telemetry;
mod templates;
mod test_events;
#[cfg(test)]
mod testing;
mod text_diff;
mod themes;
mod updater;
mod views;
mod visited;
mod window;
mod window_state;
mod workbench;
mod workspace;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_plugin_manager::{DisabledList, Origin, PluginDirs};
use devforge_store::Store;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

use projects::{ProjectInfo, Projects, Shell};
use recent::RecentProjects;
use settings::SettingsService;
use window::{PROJECT_WINDOW_PREFIX, WELCOME_WINDOW};
use window_state::WindowStates;

pub use bridge::{Bridge, Outbound, bulk_frame};
pub use core::{AppInfo, Core};
pub use i18n::{CHANGED, I18nState, LocaleInfo, PLATFORM, Translations, negotiate};
pub use licensing::{LicenseActivation, LicenseView, Licensing, Step};
pub use projects::RECENT_CHANGED;
pub use recent::RecentProject;
pub use window::{Boot, ThemePreference, View};
pub use workbench::{
    Alignment, Anchor, Layout, Panel, StatusBarWidget, ToolWindow, Workbench, WorkbenchState,
};

/// Starts a protocol session for the calling window whose messages go to `channel`.
#[tauri::command]
fn dfp_connect(
    bridge: tauri::State<'_, Bridge>,
    webview: tauri::Webview,
    channel: Channel<InvokeResponseBody>,
) -> Result<(), devforge_base::Error> {
    bridge.connect(webview.label(), move |outbound| {
        let body = match outbound {
            Outbound::Json(text) => InvokeResponseBody::Json(text),
            Outbound::Bytes(bytes) => InvokeResponseBody::Raw(bytes),
        };
        channel.send(body).is_ok()
    })
}

/// Sends one JSON-encoded message from the calling window to the core.
#[tauri::command]
fn dfp_send(
    bridge: tauri::State<'_, Bridge>,
    webview: tauri::Webview,
    message: String,
) -> Result<(), devforge_base::Error> {
    bridge.send(webview.label(), &message)
}

/// The windowing side of opening projects.
#[derive(Debug)]
struct TauriShell {
    app: AppHandle,
    /// Project path → label of its window.
    windows: Mutex<HashMap<String, String>>,
    next: AtomicU64,
    /// The window the user works in, for menu commands.
    focused: Mutex<String>,
}

impl TauriShell {
    fn new(app: AppHandle) -> Self {
        Self {
            app,
            windows: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            focused: Mutex::new(WELCOME_WINDOW.to_string()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.windows.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Forgets a closed project window; returns whether any project window is left.
    fn closed(&self, label: &str) -> bool {
        let mut windows = self.lock();
        windows.retain(|_, open| open != label);
        !windows.is_empty()
    }
}

impl TauriShell {
    /// The window menu commands go to: the one last worked in, or while that one is gone (none
    /// has the focus right after starting in the background) the project opened last.
    fn focused(&self) -> String {
        let focused = self
            .focused
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if self.app.get_webview_window(&focused).is_some() {
            return focused;
        }
        let last = self.open_projects().pop();
        last.and_then(|path| self.lock().get(&path).cloned())
            .unwrap_or(focused)
    }

    fn set_focused(&self, label: &str) {
        *self.focused.lock().unwrap_or_else(|p| p.into_inner()) = label.to_string();
    }

    /// The key of the place of window `label` (see [`window_state`]).
    fn state_key(&self, label: &str) -> Option<String> {
        if label == WELCOME_WINDOW {
            return Some(window_state::WELCOME_KEY.to_string());
        }
        self.project_of(label)
            .map(|path| window_state::project_key(&path.to_string_lossy()))
    }

    /// The open projects, in the order their windows opened.
    fn open_projects(&self) -> Vec<String> {
        let number = |label: &str| {
            label
                .strip_prefix(PROJECT_WINDOW_PREFIX)
                .and_then(|n| n.parse::<u64>().ok())
                .unwrap_or(u64::MAX)
        };
        let mut open: Vec<(u64, String)> = self
            .lock()
            .iter()
            .map(|(path, label)| (number(label), path.clone()))
            .collect();
        open.sort();
        open.into_iter().map(|(_, path)| path).collect()
    }
}

impl Shell for TauriShell {
    fn pick_file(&self, directory: Option<&std::path::Path>) -> Option<PathBuf> {
        let mut dialog = self.app.dialog().file();
        if let Some(directory) = directory {
            dialog = dialog.set_directory(directory);
        }
        dialog
            .blocking_pick_file()
            .and_then(|path| path.into_path().ok())
    }

    fn quit(&self) {
        self.app.exit(0);
    }

    fn open_url(&self, url: &str) -> Result<(), devforge_base::Error> {
        // The system's own handler of web addresses; the address was checked to be one.
        let mut command = if cfg!(target_os = "macos") {
            let mut command = std::process::Command::new("open");
            command.arg(url);
            command
        } else if cfg!(windows) {
            let mut command = std::process::Command::new("rundll32");
            command.args(["url.dll,FileProtocolHandler", url]);
            command
        } else {
            let mut command = std::process::Command::new("xdg-open");
            command.arg(url);
            command
        };
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| {
                devforge_base::Error::new("shell.open-failed").with("reason", e.to_string())
            })
    }

    fn reveal(&self, path: &std::path::Path) -> Result<(), devforge_base::Error> {
        let mut command = if cfg!(target_os = "macos") {
            let mut command = std::process::Command::new("open");
            command.arg("-R").arg(path);
            command
        } else if cfg!(windows) {
            let mut command = std::process::Command::new("explorer");
            let mut select = std::ffi::OsString::from("/select,");
            select.push(path);
            command.arg(select);
            command
        } else {
            // No common way to select a file: its folder is opened.
            let mut command = std::process::Command::new("xdg-open");
            command.arg(path.parent().unwrap_or(path));
            command
        };
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| {
                devforge_base::Error::new("shell.reveal-failed").with("reason", e.to_string())
            })
    }

    fn trash(&self, paths: &[PathBuf]) -> Result<(), devforge_base::Error> {
        trash::delete_all(paths).map_err(|e| {
            devforge_base::Error::new("file.trash-failed").with("reason", e.to_string())
        })
    }

    fn project_of(&self, window: &str) -> Option<PathBuf> {
        self.lock()
            .iter()
            .find(|(_, label)| label.as_str() == window)
            .map(|(path, _)| PathBuf::from(path))
    }

    fn close_window(&self, window: &str) -> Result<(), devforge_base::Error> {
        if let Some(window) = self.app.get_webview_window(window) {
            window.close().map_err(|e| {
                devforge_base::Error::new("window.close-failed").with("reason", e.to_string())
            })?;
        }
        Ok(())
    }

    fn pick_folder(&self) -> Option<PathBuf> {
        self.app
            .dialog()
            .file()
            .blocking_pick_folder()
            .and_then(|path| path.into_path().ok())
    }

    fn save_file(&self, name: &str) -> Option<PathBuf> {
        self.app
            .dialog()
            .file()
            .set_file_name(name)
            .blocking_save_file()
            .and_then(|path| path.into_path().ok())
    }

    fn show_project(&self, project: &ProjectInfo) -> Result<(), devforge_base::Error> {
        let failed = |e: tauri::Error| {
            devforge_base::Error::new("window.open-failed").with("reason", e.to_string())
        };
        let existing = self
            .lock()
            .get(&project.path)
            .and_then(|label| self.app.get_webview_window(label));
        if let Some(window) = existing {
            let _ = window.unminimize();
            window.set_focus().map_err(failed)?;
        } else {
            let label = format!(
                "{PROJECT_WINDOW_PREFIX}{}",
                self.next.fetch_add(1, Ordering::Relaxed)
            );
            // Not under the lock: window events, which take it, run while the window is built.
            window::create_project(&self.app, &label, project, theme_of(&self.app))
                .map_err(failed)?;
            self.lock().insert(project.path.clone(), label);
            remember_projects(&self.app);
        }
        if let Some(welcome) = self.app.get_webview_window(WELCOME_WINDOW) {
            let _ = welcome.close();
        }
        Ok(())
    }
}

/// Logs to stderr and to a daily file in the application's log folder, at `info` unless
/// `DEVFORGE_LOG` says otherwise; the writer lives as long as the application.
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

fn start_logging(app: &AppHandle) {
    let config = devforge_log::LogConfig {
        directory: app.path().app_log_dir().ok(),
        ..devforge_log::LogConfig::default()
    };
    match devforge_log::init(&config) {
        Ok(guard) => {
            app.manage(guard);
        }
        Err(error) => eprintln!("logging is off: {error}"),
    }
}

/// The core with the language packs shipped with the application and those the user
/// installed, and the application database.
/// Tells the updater what is running and how it is installed, and how to restart into an
/// update; then lets it check.
fn start_updates(app: &AppHandle, core: &Core) {
    let updater = core.updater();
    updater.set_current(app.package_info().version.clone());
    if let Ok(exe) = std::env::current_exe() {
        updater.set_installation(devforge_updater::Installation::detect(
            std::env::consts::OS,
            &exe,
            std::env::var_os("APPIMAGE").map(std::path::PathBuf::from),
        ));
    }
    let handle = app.clone();
    updater.set_restart(Box::new(move |applied| match applied {
        devforge_updater::Applied::Restart => handle.request_restart(),
        devforge_updater::Applied::Quit => handle.exit(0),
    }));
    updater.start();
}

fn start_core(app: &AppHandle, shell: Arc<TauriShell>) -> Result<Core, devforge_base::Error> {
    let translations = Translations::new(i18n::system_locales())?;
    let store = match app.path().config_dir() {
        Ok(config) => Store::open(&config.join("devforge").join("app.db")).unwrap_or_else(|error| {
            tracing::error!(code = error.code(), %error, "the application database is unavailable");
            Store::in_memory().expect("an in-memory database always opens")
        }),
        Err(_) => Store::in_memory()?,
    };
    let store = Arc::new(store);
    let states = WindowStates::new(Arc::clone(&store)).or_else(|error| {
        tracing::error!(code = error.code(), %error, "window places are unavailable");
        WindowStates::new(Arc::new(Store::in_memory()?))
    })?;
    app.manage(Arc::new(states));
    let recent = RecentProjects::new(Arc::clone(&store), app.path().home_dir().ok())?;
    let platform = devforge_base::PluginId::parse(i18n::PLATFORM)?;
    let settings_file = app
        .path()
        .config_dir()
        .ok()
        .map(|dir| dir.join("devforge").join("settings.json"));
    let settings = SettingsService::new(&platform, settings_file)?;
    let core = Core::new(
        translations,
        Workbench::new(),
        Projects::new(recent, shell),
        settings,
        store,
    )?;
    // The user's plugins first: their copy of a plugin wins over the shipped one.
    let mut roots = Vec::new();
    if let Ok(data) = app.path().data_dir() {
        roots.push((PluginDirs::under(&data), Origin::User));
    }
    if let Ok(resources) = app.path().resource_dir() {
        roots.push((PluginDirs::new(resources.join("plugins")), Origin::Bundled));
    }
    let disabled = match roots.iter().find(|(_, origin)| *origin == Origin::User) {
        Some((dirs, _)) => DisabledList::load(dirs.disabled_list()).unwrap_or_else(|error| {
            tracing::warn!(code = error.code(), %error, "the disabled plugin list is unreadable");
            DisabledList::default()
        }),
        None => DisabledList::default(),
    };
    // Packages to install from: shipped with the application, and the user's own.
    let mut catalog = Vec::new();
    if let Ok(data) = app.path().data_dir() {
        catalog.push(data.join("devforge").join("plugin-catalog"));
    }
    if let Ok(resources) = app.path().resource_dir() {
        catalog.push(resources.join("plugin-catalog"));
    }
    core.plugins().set_catalog(catalog);
    // What can be made again (indexes, plugins' caches) goes to the system's cache folder,
    // which backups and cleaners treat as such.
    if let Ok(cache) = app.path().cache_dir() {
        let cache = cache.join("devforge");
        core.plugins().set_cache_root(cache.join("plugin-cache"));
        core.indexing().set_root(cache.join("index"));
        core.marketplace().set_cache(cache.join("marketplace"));
        core.updater().set_cache(cache.join("updates"));
        core.declared_indexes()
            .shared()
            .set_dir(cache.join(shared_indexes::SHARED_DIR));
    }
    core.telemetry().set_meta(devforge_telemetry::Meta::current(
        &app.package_info().version.to_string(),
        &core.translations().state().locale,
    ));
    if let Ok(data) = app.path().data_dir() {
        core.telemetry()
            .set_dir(data.join("devforge").join("telemetry"));
        remove_moved_caches(&data.join("devforge"));
        core.plugins()
            .set_data_root(data.join("devforge").join("plugin-data"));
        core.language_servers()
            .set_shadow_log(Arc::new(devforge_shadow::Log::new(
                data.join("devforge").join("shadow"),
            )));
        core.scratches()
            .set_dir(data.join("devforge").join("scratches"));
        if let Err(error) = core.use_resources(data.join("devforge").join("resources")) {
            tracing::warn!(%error, "plugin resources are unavailable");
        }
    }
    let loading = std::time::Instant::now();
    for problem in core.load_plugins(&roots, &disabled) {
        tracing::warn!(code = problem.code(), %problem, "a plugin was not loaded");
    }
    core.telemetry().recorder().time(
        "startup.plugins",
        u64::try_from(loading.elapsed().as_millis()).unwrap_or(u64::MAX),
    );
    core.telemetry().start();
    core.marketplace().start();
    start_updates(app, &core);
    if let Ok(config) = app.path().config_dir() {
        let file = config.join("devforge").join("keymap.json");
        if let Err(error) = core.menus().load_keymap(file) {
            tracing::warn!(code = error.code(), %error, "the keymap is unreadable");
        }
    }
    Ok(core)
}

/// Starts the desktop application and blocks until it exits.
pub fn run() {
    run_with(tauri::generate_context!(), |_, _| {});
}

/// Starts the desktop application of a distribution built on this one: its own `context`
/// (product, icons, shipped plugins), and `start` called once the core is up, before any
/// window opens, such as to install the distribution's licensing.
pub fn run_with(
    context: tauri::Context<tauri::Wry>,
    start: impl FnOnce(&tauri::AppHandle, &Arc<Core>) + Send + 'static,
) {
    // Asks the user's shell early, so nothing started later waits for it.
    std::thread::spawn(devforge_base::programs::search_path);
    let exiting = Arc::new(AtomicBool::new(false));
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol(plugin_files::SCHEME, |context, request, responder| {
            let app = context.app_handle().clone();
            let path = plugin_files::decode_path(request.uri().path());
            // Reading a file never holds up the window's event loop.
            std::thread::spawn(move || responder.respond(serve_plugin_file(&app, &path)));
        })
        .invoke_handler(tauri::generate_handler![dfp_connect, dfp_send])
        .setup(|app| {
            start_logging(app.handle());
            let shell = Arc::new(TauriShell::new(app.handle().clone()));
            let core = Arc::new(start_core(app.handle(), Arc::clone(&shell))?);
            start(app.handle(), &core);
            let sessions = Arc::clone(&core);
            app.manage(Bridge::new(Arc::new(move |window: &str, endpoint: &_| {
                sessions.session(window, endpoint)
            })));
            let handle = app.handle().clone();
            core.menus().observe(move || {
                let app = handle.clone();
                let _ = handle.run_on_main_thread(move || refresh_menu(&app));
            });
            app.manage(core);
            app.manage(shell);
            refresh_menu(app.handle());
            if !reopen_projects(app.handle()) {
                window::create_welcome(app.handle(), theme_of(app.handle()))?;
            }
            Ok(())
        })
        .on_menu_event(|app, event| {
            let id = event.id().0.clone();
            let window = app.state::<Arc<TauriShell>>().focused();
            let core = Arc::clone(app.state::<Arc<Core>>().inner());
            // Commands may block (a folder picker); never on the main thread.
            std::thread::spawn(move || {
                if let Err(error) = core.menus().run_native(&window, &id) {
                    tracing::warn!(code = error.code(), %error, action = id, "a menu action failed");
                }
            });
        })
        .on_window_event({
            let exiting = Arc::clone(&exiting);
            move |window, event| match event {
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                    track_place(window);
                }
                tauri::WindowEvent::Destroyed => {
                    window_destroyed(window.app_handle(), window.label(), &exiting);
                }
                tauri::WindowEvent::Focused(true) => {
                    let app = window.app_handle();
                    app.state::<Arc<TauriShell>>().set_focused(window.label());
                    refresh_menu(app);
                }
                _ => {}
            }
        })
        .build(context);
    let app = match app {
        Ok(app) => app,
        Err(error) => {
            tracing::error!(%error, "the desktop application failed to start");
            std::process::exit(1);
        }
    };
    app.run(move |app, event| {
        if let tauri::RunEvent::ExitRequested { code, api, .. } = event {
            // The system's quit (not ours, which carries a code) asks first too.
            if code.is_none() {
                let window = app.state::<Arc<TauriShell>>().focused();
                if !app.state::<Arc<Core>>().quit().request(&window) {
                    api.prevent_exit();
                    return;
                }
            }
            exiting.store(true, Ordering::SeqCst);
            remember_session(app);
            app.state::<Arc<Core>>().exiting();
        }
    });
}

/// The theme the user chose, for a new window's first frame.
fn theme_of(app: &AppHandle) -> window::WindowTheme {
    let Some(core) = app.try_state::<Arc<Core>>() else {
        return window::WindowTheme::default();
    };
    let setting = core.settings().settings().get(settings::THEME);
    window::WindowTheme::resolve(setting.as_ref(), core.themes())
}

/// Answers a `devforge-plugin` request: a file of a plugin's `ui/` folder, or 404.
fn serve_plugin_file(app: &AppHandle, path: &str) -> tauri::http::Response<Vec<u8>> {
    let builder = tauri::http::Response::builder()
        // Modules are fetched in CORS mode from the page's own origin.
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-cache");
    let found = app
        .try_state::<Arc<Core>>()
        .ok_or_else(|| devforge_base::Error::new("plugin.file.not-found"))
        .and_then(|core| core.plugin_files().resolve(path))
        .and_then(|served| {
            std::fs::read(&served.file)
                .map(|bytes| (bytes, served.mime, served.policy))
                .map_err(|e| {
                    devforge_base::Error::new("plugin.file.unreadable")
                        .with("reason", e.to_string())
                })
        });
    let response = match found {
        Ok((bytes, mime, policy)) => {
            let builder = builder.status(200).header("Content-Type", mime);
            let builder = match policy {
                Some(policy) => builder.header("Content-Security-Policy", policy),
                None => builder,
            };
            builder.body(bytes)
        }
        Err(error) => {
            tracing::debug!(code = error.code(), path, "plugin file not served");
            builder.status(404).body(Vec::new())
        }
    };
    response.unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

/// Shows the main menu of the focused window as the native menu bar. Only macOS has one; the
/// other systems draw the menu in the window's title bar.
fn refresh_menu(app: &AppHandle) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let window = app.state::<Arc<TauriShell>>().focused();
    let menus = Arc::clone(app.state::<Arc<Core>>().menus());
    let nodes = menus.main_menu(&window);
    let name = app
        .config()
        .product_name
        .clone()
        .unwrap_or_else(|| "DevForge".to_string());
    let texts = native_menu::AppMenuTexts {
        services: menus.platform_text("appMenu.services", &name),
        hide: menus.platform_text("appMenu.hide", &name),
        hide_others: menus.platform_text("appMenu.hideOthers", &name),
        show_all: menus.platform_text("appMenu.showAll", &name),
        quit: menus.platform_text("appMenu.quit", &name),
        app: name,
    };
    match native_menu::build(app, &texts, &nodes).and_then(|menu| app.set_menu(menu)) {
        Ok(_) => {}
        Err(error) => tracing::error!(%error, "building the menu bar failed"),
    }
}

/// Follows where a window is, for the next time it opens.
fn track_place(window: &tauri::Window) {
    let app = window.app_handle();
    let Some(key) = app.state::<Arc<TauriShell>>().state_key(window.label()) else {
        return;
    };
    let Some(bounds) = window::bounds_of(window) else {
        return;
    };
    let states = app.state::<Arc<WindowStates>>();
    if bounds.maximized {
        // The place to go back to is the one before maximizing.
        states.track_maximized(&key, true);
    } else {
        states.track(&key, bounds);
    }
}

/// Writes where the windows are and, when quitting, which projects are open.
fn remember_session(app: &AppHandle) {
    app.state::<Arc<Core>>().hot_exit().flush();
    let states = app.state::<Arc<WindowStates>>();
    if let Err(error) = states.flush() {
        tracing::warn!(code = error.code(), %error, "window places were not saved");
    }
    remember_projects(app);
}

/// Writes which projects are open: as each opens and closes too, so that they come back after
/// the application was killed or the machine went down.
fn remember_projects(app: &AppHandle) {
    let open = app.state::<Arc<TauriShell>>().open_projects();
    if let Err(error) = app.state::<Arc<WindowStates>>().set_open_projects(&open) {
        tracing::warn!(code = error.code(), %error, "the open projects were not saved");
    }
}

/// Opens the projects open when the application last quit, if the user wants that; whether
/// any opened.
fn reopen_projects(app: &AppHandle) -> bool {
    let core = app.state::<Arc<Core>>();
    let wanted = core
        .settings()
        .settings()
        .get(settings::REOPEN_PROJECTS)
        .and_then(|value| value.as_bool())
        .unwrap_or(true);
    if !wanted {
        return false;
    }
    let mut opened = false;
    for path in app.state::<Arc<WindowStates>>().open_projects() {
        match core.projects().open(std::path::Path::new(&path)) {
            Ok(_) => opened = true,
            Err(error) => {
                tracing::warn!(code = error.code(), %error, path, "a project did not reopen");
            }
        }
    }
    opened
}

/// Ends the window's session; closing the last project window brings the welcome window back.
fn window_destroyed(app: &AppHandle, label: &str, exiting: &AtomicBool) {
    if let Err(error) = app.state::<Arc<WindowStates>>().flush() {
        tracing::warn!(code = error.code(), %error, "window places were not saved");
    }
    app.state::<Bridge>().disconnect(label);
    app.state::<Arc<Core>>().window_closed(label);
    if !label.starts_with(PROJECT_WINDOW_PREFIX) {
        return;
    }
    let others = app.state::<Arc<TauriShell>>().closed(label);
    if exiting.load(Ordering::SeqCst) {
        return;
    }
    remember_projects(app);
    if !others && let Err(error) = window::create_welcome(app, theme_of(app)) {
        tracing::error!(%error, "reopening the welcome window failed");
    }
}
