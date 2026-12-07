//! The main window and its chrome.
//!
//! The window starts hidden and is shown by the shell once the page has loaded, so a failing
//! page never leaves an invisible window behind. A boot script, run before any page script,
//! hands the page the platform and theme and sets the theme class, so the first frame is
//! already painted in the right colors; the window background matches the page background
//! for the same reason.
//!
//! On macOS the native window stays (rounded corners, shadow, edge resizing, the traffic
//! lights) with the title bar drawn by the page underneath; elsewhere the window has no
//! decorations and the page draws its own window controls.

use serde::Serialize;
use tauri::webview::PageLoadEvent;
use tauri::window::Color;
use tauri::{AppHandle, Theme, WebviewUrl, WebviewWindowBuilder};

pub const MAIN_WINDOW: &str = "main";

/// The global the boot script defines for the page.
pub const BOOT_GLOBAL: &str = "__DEVFORGE_BOOT__";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

/// What the page knows before its first script runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Boot {
    /// `macos`, `windows`, `linux`, …
    pub os: String,
    pub theme: ThemePreference,
}

impl Boot {
    /// Boot data for this machine. The theme preference comes from the settings once the
    /// shell reads them; until then the system theme applies.
    pub fn current() -> Self {
        Self {
            os: std::env::consts::OS.to_string(),
            theme: ThemePreference::System,
        }
    }

    /// Whether the window is dark given the system theme.
    pub fn is_dark(&self, system: Theme) -> bool {
        match self.theme {
            ThemePreference::Dark => true,
            ThemePreference::Light => false,
            ThemePreference::System => system == Theme::Dark,
        }
    }
}

/// The script that defines the boot global and sets the theme class before the page loads.
pub fn boot_script(boot: &Boot) -> String {
    let data = serde_json::to_string(boot).expect("boot data always serializes");
    format!(
        r#"window.{BOOT_GLOBAL} = {data};
(function () {{
  var theme = window.{BOOT_GLOBAL}.theme;
  var dark = theme === "dark" || (theme === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.classList.toggle("dark", dark);
  document.documentElement.dataset.os = window.{BOOT_GLOBAL}.os;
}})();"#
    )
}

/// The page background (`--df-bg` in the front end's tokens), so showing the window never
/// flashes another color.
pub fn background(dark: bool) -> Color {
    if dark {
        Color(0x1b, 0x1d, 0x22, 0xff)
    } else {
        Color(0xf7, 0xf8, 0xfa, 0xff)
    }
}

pub fn create_main(app: &AppHandle, boot: &Boot) -> tauri::Result<()> {
    let builder = WebviewWindowBuilder::new(app, MAIN_WINDOW, WebviewUrl::default())
        .title("DevForge")
        .inner_size(1280.0, 800.0)
        .min_inner_size(800.0, 560.0)
        .center()
        .visible(false)
        .background_color(background(boot.is_dark(Theme::Light)))
        .initialization_script(boot_script(boot))
        .on_page_load(|window, payload| {
            if payload.event() == PageLoadEvent::Finished {
                let _ = window.show();
                let _ = window.set_focus();
            }
        });

    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(14.0, 18.0));

    #[cfg(not(target_os = "macos"))]
    let builder = builder.decorations(false);

    let window = builder.build()?;
    // The system theme is only known once the window exists.
    if let Ok(system) = window.theme() {
        let _ = window.set_background_color(Some(background(boot.is_dark(system))));
    }
    Ok(())
}

#[cfg(test)]
#[path = "window_test.rs"]
mod tests;
