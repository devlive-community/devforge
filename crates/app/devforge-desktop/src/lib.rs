//! The DevForge desktop shell: a Tauri window around the web front end. The shell owns the
//! window and its chrome only; everything the IDE does reaches the core through the DevForge
//! Protocol.

mod window;

pub use window::{Boot, ThemePreference};

/// Starts the desktop application and blocks until it exits.
pub fn run() {
    let result = tauri::Builder::default()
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
