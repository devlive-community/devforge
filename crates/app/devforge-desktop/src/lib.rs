//! The DevForge desktop shell: a Tauri window around the web front end. The shell owns the
//! window and its chrome only; everything the IDE does reaches the core through the DevForge
//! Protocol.

mod bridge;
mod core;
mod i18n;
mod sessions;
mod window;
mod workbench;

use std::sync::Arc;

use devforge_plugin_manager::PluginDirs;
use tauri::Manager;
use tauri::ipc::{Channel, InvokeResponseBody};

pub use bridge::{Bridge, Outbound, bulk_frame};
pub use core::{AppInfo, Core};
pub use i18n::{CHANGED, I18nState, LocaleInfo, PLATFORM, Translations, negotiate};
pub use window::{Boot, ThemePreference};
pub use workbench::{
    Alignment, Anchor, Layout, Panel, StatusBarWidget, ToolWindow, Workbench, WorkbenchState,
};

/// Starts a protocol session whose messages go to `channel`.
#[tauri::command]
fn dfp_connect(
    bridge: tauri::State<'_, Bridge>,
    channel: Channel<InvokeResponseBody>,
) -> Result<(), devforge_base::Error> {
    bridge.connect(move |outbound| {
        let body = match outbound {
            Outbound::Json(text) => InvokeResponseBody::Json(text),
            Outbound::Bytes(bytes) => InvokeResponseBody::Raw(bytes),
        };
        channel.send(body).is_ok()
    })
}

/// Sends one JSON-encoded message to the core.
#[tauri::command]
fn dfp_send(bridge: tauri::State<'_, Bridge>, message: String) -> Result<(), devforge_base::Error> {
    bridge.send(&message)
}

/// The core with the language packs shipped with the application and those the user
/// installed.
fn start_core(app: &tauri::AppHandle) -> Result<Core, devforge_base::Error> {
    let translations = Translations::new(i18n::system_locales())?;
    let mut roots = Vec::new();
    if let Ok(resources) = app.path().resource_dir() {
        roots.push(PluginDirs::new(resources.join("plugins")));
    }
    if let Ok(data) = app.path().data_dir() {
        roots.push(PluginDirs::under(&data));
    }
    for dirs in &roots {
        for problem in translations.load_packs(dirs) {
            tracing::warn!(code = problem.code(), %problem, "skipping a language pack");
        }
    }
    Ok(Core::new(translations, Workbench::new()))
}

/// Starts the desktop application and blocks until it exits.
pub fn run() {
    let result = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![dfp_connect, dfp_send])
        .setup(|app| {
            let core = Arc::new(start_core(app.handle())?);
            app.manage(Bridge::new(Arc::new(move |endpoint: &_| {
                core.session(endpoint)
            })));
            window::create_main(app.handle(), &Boot::current())?;
            Ok(())
        })
        .run(tauri::generate_context!());
    if let Err(error) = result {
        tracing::error!(%error, "the desktop application failed");
        std::process::exit(1);
    }
}
