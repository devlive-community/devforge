//! The workbench: the tool windows and status bar widgets plugins contribute, and how the
//! user arranged them.
//!
//! Tool windows sit on three anchors (left, right, bottom); each anchor shows at most one of
//! them, at a size the user drags; every window has its own layout. The core keeps the layout so it outlives the page and can
//! later be saved with the project; the page sends every change with `workbench/setLayout`
//! and every session hears `workbench/changed`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use devforge_base::{PluginId, Result};
use devforge_protocol::{Endpoint, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sessions::{Listeners, from_value, lock, to_value};

/// Sent to every session when contributions or the layout change.
pub const CHANGED: &str = "workbench/changed";

/// Smallest and largest size of a tool window panel, in CSS pixels.
pub const MIN_PANEL: u32 = 120;
pub const MAX_PANEL: u32 = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Anchor {
    Left,
    Right,
    Bottom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolWindow {
    /// Unique across plugins: `<plugin id>.<name>`.
    pub id: String,
    pub plugin: PluginId,
    /// Translation key in the plugin's messages.
    pub title: String,
    /// Built-in icon name; `None` shows the title's first letter.
    pub icon: Option<String>,
    pub anchor: Anchor,
    /// Whether a declarative view fills it (`views/get` with the window id).
    pub has_view: bool,
    /// A UI module of the plugin that fills it: a path under the plugin's `ui/` folder.
    pub module: Option<String>,
    /// An HTML page of the plugin shown in a sandboxed frame, under its `ui/` folder.
    pub webview: Option<String>,
    /// The plugin's version, so a page loads an updated module anew.
    pub version: String,
    /// A view of the platform's own that fills it, such as `run` (the run console).
    #[serde(default)]
    pub builtin: Option<String>,
    /// Lower comes first on its side's stripe; ties go by id.
    #[serde(default)]
    pub order: i32,
    /// Whether it has a button on its stripe unless the user chooses otherwise; without one it
    /// is opened from the list of the others.
    #[serde(default = "shown")]
    pub button: bool,
}

pub(crate) fn shown() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Alignment {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusBarWidget {
    pub id: String,
    pub plugin: PluginId,
    pub alignment: Alignment,
    /// Translation key in the plugin's messages.
    pub text: String,
    /// Translation key of the tooltip.
    pub tooltip: Option<String>,
    /// Lower comes first within an alignment.
    pub order: i32,
    /// A UI module under the plugin's `ui/` folder that draws the widget (live text, a popup);
    /// `text` names it then, and shows while it loads or when it fails.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// The plugin's version, so a new one's module is loaded afresh.
    #[serde(default)]
    pub version: String,
}

/// One anchor's panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Panel {
    /// The tool window shown, if any.
    pub open: Option<String>,
    pub size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub left: Panel,
    pub right: Panel,
    pub bottom: Panel,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            left: Panel {
                open: None,
                size: 280,
            },
            right: Panel {
                open: None,
                size: 320,
            },
            bottom: Panel {
                open: None,
                size: 240,
            },
        }
    }
}

impl Layout {
    fn panel_mut(&mut self, anchor: Anchor) -> &mut Panel {
        match anchor {
            Anchor::Left => &mut self.left,
            Anchor::Right => &mut self.right,
            Anchor::Bottom => &mut self.bottom,
        }
    }
}

/// What `workbench/state` answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchState {
    pub tool_windows: Vec<ToolWindow>,
    pub status_bar_widgets: Vec<StatusBarWidget>,
    pub layout: Layout,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetLayoutParams {
    layout: Layout,
}

#[derive(Debug, Default)]
struct Inner {
    tool_windows: Vec<ToolWindow>,
    status_bar_widgets: Vec<StatusBarWidget>,
    /// Each window arranges the panels its own way; keyed by window label.
    layouts: HashMap<String, Layout>,
}

#[derive(Debug, Default)]
pub struct Workbench {
    inner: Mutex<Inner>,
    listeners: Listeners,
}

impl Workbench {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a tool window, replacing one with the same id.
    pub fn add_tool_window(&self, window: ToolWindow) {
        self.update(|state| {
            state.tool_windows.retain(|w| w.id != window.id);
            state.tool_windows.push(window);
            state
                .tool_windows
                .sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        });
    }

    /// Adds a status bar widget, replacing one with the same id.
    pub fn add_status_bar_widget(&self, widget: StatusBarWidget) {
        self.update(|state| {
            state.status_bar_widgets.retain(|w| w.id != widget.id);
            state.status_bar_widgets.push(widget);
            state
                .status_bar_widgets
                .sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        });
    }

    /// Removes everything `plugin` contributed, e.g. when it is unloaded.
    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.update(|state| {
            state.tool_windows.retain(|w| &w.plugin != plugin);
            state.status_bar_widgets.retain(|w| &w.plugin != plugin);
        });
    }

    /// The contributions and `window`'s layout.
    pub fn state(&self, window: &str) -> WorkbenchState {
        let inner = lock(&self.inner);
        WorkbenchState {
            tool_windows: inner.tool_windows.clone(),
            status_bar_widgets: inner.status_bar_widgets.clone(),
            layout: inner
                .layouts
                .get(window)
                .cloned()
                .unwrap_or_else(|| first_layout(&inner.tool_windows)),
        }
    }

    /// Takes the user's arrangement of `window`. A panel that names a tool window not on its
    /// anchor is closed, and sizes are kept within bounds.
    pub fn set_layout(&self, window: &str, layout: Layout) -> WorkbenchState {
        self.update(|inner| {
            inner.layouts.insert(window.to_string(), layout);
        });
        self.state(window)
    }

    /// Drops the layout of a window that closed.
    pub fn forget(&self, window: &str) {
        lock(&self.inner).layouts.remove(window);
    }

    /// Tells the session behind `endpoint` about future changes.
    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    fn update(&self, change: impl FnOnce(&mut Inner)) {
        {
            let mut inner = lock(&self.inner);
            change(&mut inner);
            normalize(&mut inner);
        }
        self.listeners.notify(CHANGED, Value::Null);
    }

    /// Adds the `workbench/*` methods of the session of `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("workbench/state", move |_params, _context| {
            to_value(&this.state(&label))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("workbench/setLayout", move |params, _context| {
            let params: SetLayoutParams = from_value(params)?;
            to_value(&this.set_layout(&label, params.layout))
        })?;
        Ok(())
    }
}

/// A window's layout before the user arranged it: the first tool window on the left is open
/// (the project's files, usually), the rest closed.
fn first_layout(windows: &[ToolWindow]) -> Layout {
    let mut layout = Layout::default();
    layout.left.open = windows
        .iter()
        .find(|window| window.anchor == Anchor::Left)
        .map(|window| window.id.clone());
    layout
}

fn normalize(inner: &mut Inner) {
    let windows = &inner.tool_windows;
    for layout in inner.layouts.values_mut() {
        for anchor in [Anchor::Left, Anchor::Right, Anchor::Bottom] {
            let panel = layout.panel_mut(anchor);
            panel.size = panel.size.clamp(MIN_PANEL, MAX_PANEL);
            let valid = panel.open.as_ref().is_none_or(|open| {
                windows
                    .iter()
                    .any(|window| &window.id == open && window.anchor == anchor)
            });
            if !valid {
                panel.open = None;
            }
        }
    }
}

#[cfg(test)]
#[path = "workbench_test.rs"]
mod tests;
