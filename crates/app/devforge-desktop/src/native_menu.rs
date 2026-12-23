//! The main menu as the native menu bar (macOS). Entries with a role become the system's own
//! items, so copy and paste work in every text field and the shortcuts are the system's; undo
//! and redo are the page's.

use devforge_core::MenuNode;

use crate::menus::menu_accelerator;
use tauri::menu::{Menu, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Runtime};

/// The action the application menu's Quit item runs.
pub const QUIT_ACTION: &str = "platform.quit";

/// Texts of the application menu, translated.
#[derive(Debug, Clone)]
pub struct AppMenuTexts {
    pub app: String,
    pub services: String,
    pub hide: String,
    pub hide_others: String,
    pub show_all: String,
    pub quit: String,
}

/// The menu bar for `nodes`, after the application menu.
pub fn build<R: Runtime>(
    app: &AppHandle<R>,
    texts: &AppMenuTexts,
    nodes: &[MenuNode],
) -> tauri::Result<Menu<R>> {
    let menu = Menu::new(app)?;
    let application = Submenu::with_items(
        app,
        &texts.app,
        true,
        &[
            &PredefinedMenuItem::services(app, Some(&texts.services))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, Some(&texts.hide))?,
            &PredefinedMenuItem::hide_others(app, Some(&texts.hide_others))?,
            &PredefinedMenuItem::show_all(app, Some(&texts.show_all))?,
            &PredefinedMenuItem::separator(app)?,
            // Not the system's item, so quitting asks first (see `quit.rs`).
            &MenuItem::with_id(app, QUIT_ACTION, &texts.quit, true, Some("CmdOrCtrl+Q"))?,
        ],
    )?;
    menu.append(&application)?;
    for node in nodes {
        if let Some(item) = item(app, node)? {
            menu.append(&item)?;
        }
    }
    Ok(menu)
}

fn item<R: Runtime>(app: &AppHandle<R>, node: &MenuNode) -> tauri::Result<Option<MenuItemKind<R>>> {
    Ok(Some(match node {
        MenuNode::Separator => MenuItemKind::Predefined(PredefinedMenuItem::separator(app)?),
        MenuNode::Submenu { text, children, .. } => {
            let submenu = Submenu::new(app, text, true)?;
            for child in children {
                if let Some(child) = item(app, child)? {
                    submenu.append(&child)?;
                }
            }
            MenuItemKind::Submenu(submenu)
        }
        MenuNode::Action {
            id,
            text,
            role,
            enabled,
            keybinding,
            ..
        } => match role.as_deref().map(|role| predefined(app, role, text)) {
            // The system's items undo what the system typed: the editor keeps its own history.
            _ if let Some(keys) = role.as_deref().and_then(page_role) => MenuItemKind::MenuItem(
                MenuItem::with_id(app, id.as_str(), text, *enabled, Some(keys))?,
            ),
            Some(Some(native)) => MenuItemKind::Predefined(native?),
            // A role this system has no item for.
            Some(None) => return Ok(None),
            None => MenuItemKind::MenuItem(MenuItem::with_id(
                app,
                id.as_str(),
                text,
                *enabled,
                // What the menu bar cannot run, the page does (see `Menus::bindings`).
                keybinding.as_deref().and_then(menu_accelerator),
            )?),
        },
    }))
}

/// The shortcut of a role the page carries out itself.
fn page_role(role: &str) -> Option<&'static str> {
    match role {
        "undo" => Some("CmdOrCtrl+Z"),
        "redo" => Some("CmdOrCtrl+Shift+Z"),
        _ => None,
    }
}

fn predefined<R: Runtime>(
    app: &AppHandle<R>,
    role: &str,
    text: &str,
) -> Option<tauri::Result<PredefinedMenuItem<R>>> {
    let text = Some(text);
    Some(match role {
        "cut" => PredefinedMenuItem::cut(app, text),
        "copy" => PredefinedMenuItem::copy(app, text),
        "paste" => PredefinedMenuItem::paste(app, text),
        "selectAll" => PredefinedMenuItem::select_all(app, text),
        "minimize" => PredefinedMenuItem::minimize(app, text),
        "zoom" => PredefinedMenuItem::maximize(app, text),
        "closeWindow" => PredefinedMenuItem::close_window(app, text),
        "quit" => PredefinedMenuItem::quit(app, text),
        _ => return None,
    })
}
