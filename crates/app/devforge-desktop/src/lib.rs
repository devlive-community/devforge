//! The DevForge desktop shell: a Tauri window around the web front end. The shell owns the
//! window and its chrome only; everything the IDE does reaches the core through the DevForge
//! Protocol.

mod bridge;
mod core;
mod window;

use std::sync::Arc;

use tauri::ipc::{Channel, InvokeResponseBody};

pub use bridge::{Bridge, Outbound, bulk_frame};
pub use core::AppInfo;
pub use window::{Boot, ThemePreference};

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

/// Starts the desktop application and blocks until it exits.
pub fn run() {
    let result = tauri::Builder::default()
        .manage(Bridge::new(Arc::new(core::new_session)))
        .invoke_handler(tauri::generate_handler![dfp_connect, dfp_send])
        .setup(|app| {
            window::create_main(app.handle(), &Boot::current())?;
            Ok(())
        })
        .run(tauri::generate_context!());
    if let Err(error) = result {
        tracing::error!(%error, "the desktop application failed");
        std::process::exit(1);
    }
}
