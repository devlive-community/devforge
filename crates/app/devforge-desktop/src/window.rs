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
use std::sync::Arc;

use serde::Serialize;
use tauri::webview::PageLoadEvent;
use tauri::window::Color;
use tauri::{AppHandle, Manager, Theme, WebviewUrl, WebviewWindowBuilder};

use crate::projects::ProjectInfo;
use crate::themes::{Base, Themes};
use crate::window_state::{self, Area, Bounds, Placement, WindowStates};

pub const WELCOME_WINDOW: &str = "welcome";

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
    /// The computer the project is on, when that is another one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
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
            remote: None,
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
        window_state::WELCOME_KEY,
        (880.0, 580.0),
        (720.0, 480.0),
    )
}

/// Opens a window labelled `label` for `project`.
pub fn create_project(
    app: &AppHandle,
    label: &str,
    project: &ProjectInfo,
    remote: Option<&str>,
    theme: WindowTheme,
) -> tauri::Result<()> {
    let title = match remote {
        Some(host) => format!("{} [{host}] - DevForge", project.name),
        None => format!("{} - DevForge", project.name),
    };
    let mut boot = Boot::new(View::Project {
        project: project.clone(),
    })
    .with_theme(theme);
    boot.remote = remote.map(str::to_string);
    let key = window_state::project_key(&place(remote, &project.path));
    create(
        app,
        label,
        &title,
        &boot,
        &key,
        (1280.0, 800.0),
        (800.0, 560.0),
    )
}

/// What tells the place of a project's window from others'.
pub fn place(remote: Option<&str>, path: &str) -> String {
    match remote {
        Some(host) => format!("{host}:{path}"),
        None => path.to_string(),
    }
}

fn create(
    app: &AppHandle,
    label: &str,
    title: &str,
    boot: &Boot,
    key: &str,
    size: (f64, f64),
    min: (f64, f64),
) -> tauri::Result<()> {
    let saved = app
        .try_state::<Arc<WindowStates>>()
        .and_then(|states| states.get(key));
    let placement = Placement::of(saved.as_ref(), &screens(app), size, min);
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::default())
        .title(title)
        .inner_size(placement.width, placement.height)
        .min_inner_size(min.0, min.1);
    let builder = match placement.position {
        Some((x, y)) => builder.position(x, y),
        None => builder.center(),
    };
    let builder = builder
        .visible(false)
        .background_color(boot.background(Theme::Light))
        .initialization_script(boot_script(boot))
        // The page's own drag and drop (moving files in the project view) instead of the
        // system's file drops, which would swallow it on Windows.
        .disable_drag_drop_handler()
        .on_page_load(|window, payload| {
            if payload.event() == PageLoadEvent::Finished {
                if let Some(core) = window.try_state::<Arc<crate::core::Core>>() {
                    zoom(&window, crate::zoom::percent(core.settings()));
                }
                let _ = window.show();
                let _ = window.set_focus();
            }
        });

    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        // Centers the traffic lights on the page's 40px title bar, level with its title.
        .traffic_light_position(tauri::LogicalPosition::new(14.0, 22.0));

    #[cfg(not(target_os = "macos"))]
    let builder = builder.decorations(false);

    let window = builder.build()?;
    if placement.maximized {
        let _ = window.maximize();
    }
    // The system theme is only known once the window exists.
    if let Ok(system) = window.theme() {
        let _ = window.set_background_color(Some(boot.background(system)));
    }
    Ok(())
}

/// Shows the page of `window` at `percent` of its size, and tells it, since what the system
/// draws over the page keeps its own.
pub fn zoom(window: &tauri::WebviewWindow, percent: u64) {
    #[allow(clippy::cast_precision_loss)]
    let factor = percent as f64 / 100.0;
    let told = window.set_zoom(factor).and_then(|()| {
        window.eval(format!(
            "document.documentElement.style.setProperty('--df-zoom', '{factor}')"
        ))
    });
    if let Err(error) = told {
        tracing::warn!(%error, percent, "the size of a window was not changed");
    }
}

/// The work areas of the screens, in logical pixels.
fn screens(app: &AppHandle) -> Vec<Area> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|monitor| {
            let scale = monitor.scale_factor();
            let area = monitor.work_area();
            Area {
                x: f64::from(area.position.x) / scale,
                y: f64::from(area.position.y) / scale,
                width: f64::from(area.size.width) / scale,
                height: f64::from(area.size.height) / scale,
            }
        })
        .collect()
}

/// Where `window` is now, in logical pixels; `None` while it is minimized or full screen,
/// when its place says nothing about where it goes next time.
pub fn bounds_of<R: tauri::Runtime>(window: &tauri::Window<R>) -> Option<Bounds> {
    if window.is_minimized().unwrap_or(true) || window.is_fullscreen().unwrap_or(true) {
        return None;
    }
    let scale = window.scale_factor().ok()?;
    let position = window.outer_position().ok()?.to_logical::<f64>(scale);
    let size = window.inner_size().ok()?.to_logical::<f64>(scale);
    Some(Bounds {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        maximized: window.is_maximized().unwrap_or(false),
    })
}

#[cfg(test)]
#[path = "window_test.rs"]
mod tests;
