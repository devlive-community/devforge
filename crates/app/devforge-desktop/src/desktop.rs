//! The windows of the application on this computer: a welcome window while no project is open and
//! one per project, or for several of them (see [`crate::window_projects`]).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_store::Store;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

use crate::projects::{PROJECT_WINDOW_PREFIX, ProjectInfo, Shell};
use crate::remote::Reach;
use crate::remote::client::{File, Here, Link};
use crate::remote::link::{Errand, Start};
use crate::startup::{self, Folders};
use crate::window::{self, WELCOME_WINDOW};
use crate::window_projects::Pages;
use crate::window_state::{self, WindowStates};
use crate::{Bridge, Core, Outbound, i18n, native_menu, plugin_files, settings};

/// The label of the page calling from `webview`: that of a project added to its window, or its
/// own. A page speaks for no other window's.
fn page_of(
    shell: &TauriShell,
    webview: &tauri::Webview,
    page: Option<String>,
) -> Result<String, devforge_base::Error> {
    let own = webview.label();
    match page {
        Some(page) if page != own => {
            if shell.pages.window_of(&page).as_deref() == Some(own) {
                Ok(page)
            } else {
                Err(devforge_base::Error::new("window.projects-unavailable"))
            }
        }
        _ => Ok(own.to_string()),
    }
}

/// Starts a protocol session for the calling window whose messages go to `channel`.
#[tauri::command]
fn dfp_connect(
    bridge: tauri::State<'_, Bridge>,
    shell: tauri::State<'_, Arc<TauriShell>>,
    webview: tauri::Webview,
    page: Option<String>,
    channel: Channel<InvokeResponseBody>,
) -> Result<(), devforge_base::Error> {
    let deliver = move |outbound| {
        let body = match outbound {
            Outbound::Json(text) => InvokeResponseBody::Json(text),
            Outbound::Bytes(bytes) => InvokeResponseBody::Raw(bytes),
        };
        channel.send(body).is_ok()
    };
    let label = page_of(&shell, &webview, page)?;
    match shell.link(&label) {
        Some(link) => link.page(deliver),
        None => bridge.connect(&label, deliver),
    }
}

/// Sends one JSON-encoded message from the calling window to the core.
#[tauri::command]
fn dfp_send(
    bridge: tauri::State<'_, Bridge>,
    shell: tauri::State<'_, Arc<TauriShell>>,
    webview: tauri::Webview,
    page: Option<String>,
    message: String,
) -> Result<(), devforge_base::Error> {
    let label = page_of(&shell, &webview, page)?;
    match shell.link(&label) {
        Some(link) => link.message(&message),
        None => bridge.send(&label, &message),
    }
}

/// The windowing side of opening projects.
#[derive(Debug)]
struct TauriShell {
    app: AppHandle,
    /// Project path → label of its page.
    windows: Mutex<HashMap<String, String>>,
    /// Label of a window → its link, for projects on other computers.
    links: Mutex<HashMap<String, Arc<Link>>>,
    /// Which of the pages share a window.
    pages: Arc<Pages>,
    next: AtomicU64,
    /// The window the user works in, for menu commands.
    focused: Mutex<String>,
}

impl TauriShell {
    fn new(app: AppHandle) -> Self {
        Self {
            app,
            windows: Mutex::new(HashMap::new()),
            links: Mutex::new(HashMap::new()),
            pages: Arc::default(),
            next: AtomicU64::new(1),
            focused: Mutex::new(WELCOME_WINDOW.to_string()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.windows.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The window that shows the page `label`.
    fn webview(&self, label: &str) -> Option<tauri::WebviewWindow> {
        let window = self.pages.window_of(label);
        self.app
            .get_webview_window(window.as_deref().unwrap_or(label))
    }

    /// Ends the session of the page `label`, which nothing shows any more.
    fn end(&self, label: &str) {
        self.app.state::<Bridge>().disconnect(label);
        self.app.state::<Arc<Core>>().window_closed(label);
        self.lock().retain(|_, open| open != label);
    }

    /// Forgets a closed project window; returns whether any project window is left.
    fn closed(&self, label: &str) -> bool {
        let mut windows = self.lock();
        windows.retain(|_, open| open != label);
        let left = !windows.is_empty();
        drop(windows);
        let mut links = self.links();
        let link = links.remove(label);
        let left = left || !links.is_empty();
        drop(links);
        // Ends the program that reached the other computer, which may take a moment.
        std::thread::spawn(move || drop(link));
        left
    }

    fn links(&self) -> MutexGuard<'_, HashMap<String, Arc<Link>>> {
        self.links.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The link of window `label`, if its project is on another computer.
    fn link(&self, label: &str) -> Option<Arc<Link>> {
        self.links().get(label).cloned()
    }

    fn next_label(&self) -> String {
        format!(
            "{PROJECT_WINDOW_PREFIX}{}",
            self.next.fetch_add(1, Ordering::Relaxed)
        )
    }
}

impl TauriShell {
    /// The page menu commands go to: the one shown in the window last worked in, or while that
    /// one is gone (none has the focus right after starting in the background) the project
    /// opened last.
    fn focused(&self) -> String {
        let focused = self
            .focused
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let shown = |label: &str| self.pages.group_of(label).map(|group| group.active);
        if self.app.get_webview_window(&focused).is_some() {
            return shown(&focused).unwrap_or(focused);
        }
        let last = self
            .pages
            .paths()
            .pop()
            .and_then(|window| window.into_iter().next());
        last.and_then(|path| self.lock().get(&path).cloned())
            .and_then(|label| shown(&label))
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
        if let Some(link) = self.link(label) {
            let place = window::place(Some(&link.reach.title), &link.project.path);
            return Some(window_state::project_key(&place));
        }
        self.project_of(label)
            .map(|path| window_state::project_key(&path.to_string_lossy()))
    }
}

/// Hands `target`, a file or an address, to the system's program for it.
fn open_with_system(target: &std::ffi::OsStr) -> Result<(), devforge_base::Error> {
    let mut command = if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("open");
        command.arg(target);
        command
    } else if cfg!(windows) {
        let mut command = std::process::Command::new("rundll32");
        command.args([std::ffi::OsStr::new("url.dll,FileProtocolHandler"), target]);
        command
    } else {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(target);
        command
    };
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| devforge_base::Error::new("shell.open-failed").with("reason", e.to_string()))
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

    fn open_file(&self, path: &std::path::Path) -> Result<(), devforge_base::Error> {
        open_with_system(path.as_os_str())
    }

    fn open_url(&self, url: &str) -> Result<(), devforge_base::Error> {
        // The address was checked to be one.
        open_with_system(url.as_ref())
    }

    fn notify(&self, window: &str, title: &str, body: &str) -> Result<(), devforge_base::Error> {
        let shown = self
            .pages
            .group_of(window)
            .is_none_or(|g| g.active == window);
        let Some(window) = self.webview(window) else {
            return Ok(());
        };
        if shown && window.is_focused().unwrap_or(false) {
            return Ok(());
        }
        let _ = window.request_user_attention(Some(tauri::UserAttentionType::Informational));
        crate::desktop_notice::show(title, body);
        Ok(())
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

    fn pages(&self) -> Option<Arc<Pages>> {
        Some(Arc::clone(&self.pages))
    }

    fn add_page(&self, beside: &str, project: &ProjectInfo) -> Result<(), devforge_base::Error> {
        if self.lock().contains_key(&project.path) {
            return self.show_project(project);
        }
        let label = self.next_label();
        // Known before its page is there, which connects as soon as it loads.
        self.lock().insert(project.path.clone(), label.clone());
        if let Err(error) = self.pages.add(beside, &label, project.clone()) {
            self.lock().remove(&project.path);
            return Err(error);
        }
        remember_projects(&self.app);
        Ok(())
    }

    fn close_window(&self, window: &str) -> Result<(), devforge_base::Error> {
        if self.pages.remove(window) {
            self.end(window);
            remember_projects(&self.app);
            return Ok(());
        }
        // Its own project cannot leave a window without the others going too.
        if self
            .pages
            .group_of(window)
            .is_some_and(|g| g.pages.len() > 1)
        {
            return Err(devforge_base::Error::new("window.holds-projects"));
        }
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
            .and_then(|label| Some((label.clone(), self.webview(label)?)));
        if let Some((label, window)) = existing {
            self.pages.select(&label);
            let _ = window.unminimize();
            window.set_focus().map_err(failed)?;
        } else {
            let label = self.next_label();
            // Not under the lock: window events, which take it, run while the window is built.
            window::create_project(&self.app, &label, project, None, theme_of(&self.app))
                .map_err(failed)?;
            self.pages.opened(&label, project.clone());
            self.lock().insert(project.path.clone(), label);
            remember_projects(&self.app);
        }
        if let Some(welcome) = self.app.get_webview_window(WELCOME_WINDOW) {
            let _ = welcome.close();
        }
        Ok(())
    }

    fn show_remote(&self, reach: &Reach, path: &str) -> Result<(), devforge_base::Error> {
        let label = self.next_label();
        let here = Arc::new(LinkedWindow {
            app: self.app.clone(),
            label: label.clone(),
        });
        let link = Link::open(reach.clone(), start_of(&self.app, path), here)?;
        // Known only now that it is open: a path may be written in several ways.
        let same = self
            .links()
            .iter()
            .find(|(_, open)| open.reach.title == reach.title && open.project == link.project)
            .and_then(|(label, _)| self.app.get_webview_window(label));
        if let Some(window) = same {
            let _ = window.unminimize();
            let _ = window.set_focus();
            return Ok(());
        }
        let project = link.project.clone();
        // Before the window: its page connects as soon as it loads.
        self.links().insert(label.clone(), link);
        window::create_project(
            &self.app,
            &label,
            &project,
            Some(&reach.title),
            theme_of(&self.app),
        )
        .map_err(|e| {
            self.links().remove(&label);
            devforge_base::Error::new("window.open-failed").with("reason", e.to_string())
        })?;
        if let Some(welcome) = self.app.get_webview_window(WELCOME_WINDOW) {
            let _ = welcome.close();
        }
        Ok(())
    }
}

/// What a core on another computer is told of this one, to open `path` there.
fn start_of(app: &AppHandle, path: &str) -> Start {
    let config = app.path().config_dir().ok().map(|dir| dir.join("devforge"));
    let read = |name: &str| std::fs::read_to_string(config.as_ref()?.join(name)).ok();
    let core = app.state::<Arc<Core>>();
    Start {
        path: path.to_string(),
        os: std::env::consts::OS.to_string(),
        locale: core.translations().state().locale,
        settings: read("settings.json"),
        keymap: read("keymap.json"),
    }
}

/// What the core on another computer has done here, for its window.
struct LinkedWindow {
    app: AppHandle,
    label: String,
}

impl Here for LinkedWindow {
    fn errand(&self, errand: Errand) {
        let (app, label) = (self.app.clone(), self.label.clone());
        // Some of it takes a while; the link goes on.
        std::thread::spawn(move || {
            let core = Arc::clone(app.state::<Arc<Core>>().inner());
            let shell = Arc::clone(app.state::<Arc<TauriShell>>().inner());
            let done = match errand {
                Errand::OpenUrl { url } => core.projects().open_url(&url),
                // The link has taken it already.
                Errand::SignIn { .. } => Ok(()),
                Errand::Notify { title, body } => shell.notify(&label, &title, &body),
                Errand::OpenProject { path } => match shell.link(&label) {
                    Some(link) => shell.show_remote(&link.reach, &path),
                    None => Ok(()),
                },
                Errand::Zoom { zoom } => {
                    crate::zoom::change(core.projects().shell(), core.settings(), zoom)
                }
                Errand::CloseWindow => shell.close_window(&label),
                Errand::Quit => core
                    .menus()
                    .run_native(&label, crate::menus::QUIT_ACTION)
                    .map(|_| ()),
            };
            if let Err(error) = done {
                tracing::warn!(code = error.code(), %error, "an errand of another computer failed");
            }
        });
    }

    fn menu(&self) {
        let app = self.app.clone();
        let _ = self.app.run_on_main_thread(move || refresh_menu(&app));
    }
}

/// Logs to stderr and to a daily file in the application's log folder, at `info` unless
/// `DEVFORGE_LOG` says otherwise; the writer lives as long as the application.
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

fn folders(app: &AppHandle) -> Folders {
    let path = app.path();
    Folders {
        config: path.config_dir().ok(),
        data: path.data_dir().ok(),
        cache: path.cache_dir().ok(),
        home: path.home_dir().ok(),
        resources: path.resource_dir().ok(),
    }
}

/// The same before there is an application, as for a run without windows.
fn folders_of(package: &tauri::PackageInfo) -> Folders {
    let environment = tauri::Env::default();
    Folders {
        config: dirs::config_dir(),
        data: dirs::data_dir(),
        cache: dirs::cache_dir(),
        home: dirs::home_dir(),
        resources: tauri::utils::platform::resource_dir(package, &environment).ok(),
    }
}

/// The core, the places of windows and the updates of this computer's application.
fn start_core(app: &AppHandle, shell: Arc<TauriShell>) -> Result<Core, devforge_base::Error> {
    let folders = folders(app);
    let store = startup::open_store(&folders)?;
    let states = WindowStates::new(Arc::clone(&store)).or_else(|error| {
        tracing::error!(code = error.code(), %error, "window places are unavailable");
        WindowStates::new(Arc::new(Store::in_memory()?))
    })?;
    app.manage(Arc::new(states));
    let version = app.package_info().version.to_string();
    let secrets = Arc::new(devforge_settings::KeyringSecretStore::new());
    let core = startup::start_core(
        &folders,
        startup::Application {
            version: &version,
            locales: i18n::system_locales(),
            brief: false,
        },
        store,
        shell,
        secrets,
    )?;
    start_updates(app, &core);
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
    #[cfg(unix)]
    if let Some(code) = crate::ai_bridge::main() {
        std::process::exit(code.into());
    }
    #[cfg(windows)]
    if let Some(code) = crate::ai_confined::main() {
        std::process::exit(code);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args
        .first()
        .is_some_and(|word| word == crate::ai_command::NAME)
    {
        let place = || crate::ai_command::Place {
            folders: folders_of(context.package_info()),
            secrets: Arc::new(devforge_settings::KeyringSecretStore::new()),
            version: context.package_info().version.to_string(),
            own: false,
        };
        let code = crate::ai_command::main(place, &args[1..]);
        std::process::exit(i32::from(code != std::process::ExitCode::SUCCESS));
    }
    // Asks the user's shell early, so nothing started later waits for it.
    std::thread::spawn(devforge_base::programs::search_path);
    let exiting = Arc::new(AtomicBool::new(false));
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol(plugin_files::SCHEME, |context, request, responder| {
            let app = context.app_handle().clone();
            let path = plugin_files::decode_path(request.uri().path());
            let window = context.webview_label().to_string();
            // Reading a file never holds up the window's event loop.
            std::thread::spawn(move || responder.respond(serve_plugin_file(&app, &window, &path)));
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
            let handle = app.handle().clone();
            shell.pages.on_change(move |_| {
                let app = handle.clone();
                let _ = handle.run_on_main_thread(move || refresh_menu(&app));
            });
            let handle = app.handle().clone();
            let sizes = Arc::downgrade(core.settings());
            core.settings().observe_keys(move |keys| {
                let Some(settings) = sizes.upgrade() else {
                    return;
                };
                if keys.iter().any(|key| key == settings::ZOOM) {
                    let percent = crate::zoom::percent(&settings);
                    for window in handle.webview_windows().values() {
                        window::zoom(window, percent);
                    }
                }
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
            let link = app.state::<Arc<TauriShell>>().link(&window);
            // Commands may block (a folder picker); never on the main thread.
            std::thread::spawn(move || {
                let run = match link {
                    Some(link) if id != crate::menus::QUIT_ACTION => link.run_native(&id),
                    _ => core.menus().run_native(&window, &id).map(|_| ()),
                };
                if let Err(error) = run {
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
fn serve_plugin_file(app: &AppHandle, window: &str, path: &str) -> tauri::http::Response<Vec<u8>> {
    let builder = tauri::http::Response::builder()
        // Modules are fetched in CORS mode from the page's own origin.
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-cache");
    let missing = || devforge_base::Error::new("plugin.file.not-found");
    let link = app
        .try_state::<Arc<TauriShell>>()
        .and_then(|shell| shell.link(window));
    let found = match link {
        Some(link) => link.file(path).ok_or_else(missing),
        None => own_plugin_file(app, path),
    };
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

/// A file of a plugin of this computer.
fn own_plugin_file(app: &AppHandle, path: &str) -> Result<File, devforge_base::Error> {
    app.try_state::<Arc<Core>>()
        .ok_or_else(|| devforge_base::Error::new("plugin.file.not-found"))
        .and_then(|core| core.plugin_files().resolve(path))
        .and_then(|served| {
            std::fs::read(&served.file)
                .map(|bytes| {
                    let policy = served.policy.map(str::to_string);
                    (bytes, served.mime.to_string(), policy)
                })
                .map_err(|e| {
                    devforge_base::Error::new("plugin.file.unreadable")
                        .with("reason", e.to_string())
                })
        })
}

/// Shows the main menu of the focused window as the native menu bar. Only macOS has one; the
/// other systems draw the menu in the window's title bar.
fn refresh_menu(app: &AppHandle) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let window = app.state::<Arc<TauriShell>>().focused();
    let menus = Arc::clone(app.state::<Arc<Core>>().menus());
    let nodes = match app.state::<Arc<TauriShell>>().link(&window) {
        Some(link) => link.main_menu(),
        None => menus.main_menu(&window),
    };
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
    let open = app.state::<Arc<TauriShell>>().pages.paths();
    if let Err(error) = app.state::<Arc<WindowStates>>().set_open_windows(&open) {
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
    let shell = app.state::<Arc<TauriShell>>();
    for window in app.state::<Arc<WindowStates>>().open_windows() {
        // The page of the first that opened, which the others join.
        let mut main: Option<String> = None;
        for path in window {
            let place = std::path::Path::new(&path);
            let done = match &main {
                None => core.projects().open(place),
                Some(beside) => crate::window_projects::add(core.projects(), beside, place),
            };
            match done {
                Ok(project) if main.is_none() => {
                    main = shell.lock().get(&project.path).cloned();
                    opened = true;
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(code = error.code(), %error, path, "a project did not reopen");
                }
            }
        }
        if let Some(main) = main {
            shell.pages.select(&main);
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
    let shell = app.state::<Arc<TauriShell>>();
    for page in shell.pages.closed(label) {
        shell.end(&page);
    }
    let others = shell.closed(label);
    if exiting.load(Ordering::SeqCst) {
        return;
    }
    remember_projects(app);
    if !others && let Err(error) = window::create_welcome(app, theme_of(app)) {
        tracing::error!(%error, "reopening the welcome window failed");
    }
}
