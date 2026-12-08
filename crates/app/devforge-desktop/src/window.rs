//! The windows and their chrome: the welcome window while no project is open, and one window
//! per open project. The page decides what to draw from the view in its boot data.
//!
//! A window starts hidden and is shown by the shell once the page has loaded, so a failing
//! page never leaves an invisible window behind. A boot script, run before any page script,
//! hands the page the platform and theme and sets the theme class, so the first frame is
//! already painted in the right colors; the window background matches the page background
//! for the same reason.
//!
//! On macOS the native window stays (rounded corners, shadow, edge resizing, the traffic
//! lights) with the title bar drawn by the page underneath; elsewhere the window has no
//! decorations and the page draws its own window controls.

use std::collections::BTreeMap;

use serde::Serialize;
use tauri::webview::PageLoadEvent;
use tauri::window::Color;
use tauri::{AppHandle, Theme, WebviewUrl, WebviewWindowBuilder};

use crate::projects::ProjectInfo;
use crate::themes::{Base, Themes};

pub const WELCOME_WINDOW: &str = "welcome";
/// Project windows are labelled `project-<n>`.
pub const PROJECT_WINDOW_PREFIX: &str = "project-";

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

/// What a window shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum View {
    Welcome,
    Project { project: ProjectInfo },
}

/// What the page knows before its first script runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Boot {
    /// `macos`, `windows`, `linux`, …
    pub os: String,
    pub theme: ThemePreference,
    /// A contributed theme's colors over the platform's (see [`crate::themes`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colors: Option<BTreeMap<String, String>>,
    pub view: View,
}

/// The theme a new window starts with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowTheme {
    pub preference: ThemePreference,
    pub colors: Option<BTreeMap<String, String>>,
}

impl WindowTheme {
    /// The theme the setting `appearance.theme` names: a platform theme, or a contributed
    /// theme on its base; the system's for anything else.
    pub fn resolve(setting: Option<&serde_json::Value>, themes: &Themes) -> Self {
        let preference = Boot::theme_from(setting);
        let contributed = setting
            .and_then(serde_json::Value::as_str)
            .filter(|_| preference == ThemePreference::System)
            .and_then(|id| themes.colors(id).ok());
        match contributed {
            Some(theme) => Self {
                preference: match theme.base {
                    Base::Light => ThemePreference::Light,
                    Base::Dark => ThemePreference::Dark,
                },
                colors: Some(theme.colors),
            },
            None => Self {
                preference,
                colors: None,
            },
        }
    }
}

impl Boot {
    /// Boot data for a window showing `view` on this machine, following the system theme until
    /// [`Boot::with_theme`] says otherwise.
    pub fn new(view: View) -> Self {
        Self {
            os: std::env::consts::OS.to_string(),
            theme: ThemePreference::System,
            colors: None,
            view,
        }
    }

    /// The same boot data with the user's theme.
    pub fn with_theme(mut self, theme: WindowTheme) -> Self {
        self.theme = theme.preference;
        self.colors = theme.colors;
        self
    }

    /// The page background of the first frame, given the system theme.
    pub fn background(&self, system: Theme) -> Color {
        self.colors
            .as_ref()
            .and_then(crate::themes::background)
            .map_or_else(
                || background(self.is_dark(system)),
                |(r, g, b)| Color(r, g, b, 0xff),
            )
    }

    /// The theme the setting `appearance.theme` names; the system's for anything else.
    pub fn theme_from(setting: Option<&serde_json::Value>) -> ThemePreference {
        match setting.and_then(serde_json::Value::as_str) {
            Some("light") => ThemePreference::Light,
            Some("dark") => ThemePreference::Dark,
            _ => ThemePreference::System,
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
  var colors = window.{BOOT_GLOBAL}.colors || {{}};
  for (var name in colors) document.documentElement.style.setProperty("--df-" + name, colors[name]);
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

/// Opens the welcome window.
pub fn create_welcome(app: &AppHandle, theme: WindowTheme) -> tauri::Result<()> {
    create(
        app,
        WELCOME_WINDOW,
        "DevForge",
        &Boot::new(View::Welcome).with_theme(theme),
        (880.0, 580.0),
        (720.0, 480.0),
    )
}

/// Opens a window labelled `label` for `project`.
pub fn create_project(
    app: &AppHandle,
    label: &str,
    project: &ProjectInfo,
    theme: WindowTheme,
) -> tauri::Result<()> {
    let title = format!("{} - DevForge", project.name);
    let boot = Boot::new(View::Project {
        project: project.clone(),
    })
    .with_theme(theme);
    create(app, label, &title, &boot, (1280.0, 800.0), (800.0, 560.0))
}

fn create(
    app: &AppHandle,
    label: &str,
    title: &str,
    boot: &Boot,
    size: (f64, f64),
    min: (f64, f64),
) -> tauri::Result<()> {
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::default())
        .title(title)
        .inner_size(size.0, size.1)
        .min_inner_size(min.0, min.1)
        .center()
        .visible(false)
        .background_color(boot.background(Theme::Light))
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
        let _ = window.set_background_color(Some(boot.background(system)));
    }
    Ok(())
}

#[cfg(test)]
#[path = "window_test.rs"]
mod tests;
