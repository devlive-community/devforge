//! The main menu.
//!
//! The platform contributes the menus every window has (File, Edit, Window) through the same
//! action groups plugins use; plugins add to them by placing their actions. The core resolves
//! the menu for a window, with its texts in the active language: macOS shows it as the native
//! menu bar, the other systems draw it in the window's title bar. Choosing an entry runs its
//! command in the context of that window; entries with a role (copy, minimize, …) are carried
//! out by whoever draws the menu.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use devforge_base::{Error, PluginId, Result};
use devforge_core::{
    ActionDef, CommandRegistry, ContextKeys, GroupDef, MenuNode, MenuRegistry, Placement, WhenExpr,
};
use devforge_ext::Scope;
use devforge_protocol::{Endpoint, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::documents::Documents;
use crate::i18n::{PLATFORM, Translations};
use crate::projects::Projects;
use crate::sessions::{Listeners, Windows, from_value, to_value};
use crate::window::PROJECT_WINDOW_PREFIX;

/// The group holding the top-level menus.
pub const MAIN_MENU: &str = "MainMenu";

/// Sent to every session when the menu may look different (another language, new actions).
pub const CHANGED: &str = "menus/changed";

/// Commands of the platform's own actions.
pub const OPEN_PROJECT: &str = "platform.project.open";
pub const CLOSE_WINDOW: &str = "platform.window.close";
pub const QUIT: &str = "platform.app.quit";
pub const OPEN_FILE: &str = "platform.file.open";
pub const SAVE_ALL: &str = "platform.file.saveAll";

/// Tells a window to show a file in an editor.
pub const EDITOR_OPEN: &str = "editor/open";
/// Opens the settings dialog of the window it runs for.
pub const OPEN_SETTINGS: &str = "platform.settings.open";
/// Tells a window to show the settings dialog.
pub const SETTINGS_OPEN: &str = "settings/open";
/// Opens search everywhere in the window it runs for.
pub const SEARCH_EVERYWHERE: &str = "platform.search.everywhere";
/// Tells a window to show search everywhere.
pub const SEARCH_OPEN: &str = "search/open";
/// Opens find in files in the window it runs for.
pub const FIND_IN_FILES: &str = "platform.search.findInFiles";
/// Tells a window to show find in files.
pub const FIND_IN_FILES_OPEN: &str = "findInFiles/open";
/// Opens the plugin manager of the window it runs for.
pub const OPEN_PLUGINS: &str = "platform.plugins.open";
/// Tells a window to show the plugin manager.
pub const PLUGINS_OPEN: &str = "plugins/open";

/// Commands that open a file of an item (`{ "item": { "path": … } }`) in the window's editors.
pub const PREVIEW_FILE: &str = "platform.editor.preview";
pub const OPEN_FILE_ITEM: &str = "platform.editor.open";

/// Tells a window to act on its editors (`{ "command": "closeTab" }`, …).
pub const EDITOR_COMMAND: &str = "editor/command";

/// Commands the window's editors carry out: (command id, what the page is told).
const EDITOR_COMMANDS: [(&str, &str); 3] = [
    ("platform.editor.closeTab", "closeTab"),
    ("platform.editor.splitRight", "splitRight"),
    ("platform.editor.splitDown", "splitDown"),
];

/// An action as search finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchableAction {
    pub id: String,
    pub text: String,
    /// The menus it sits in, e.g. `File`.
    pub location: String,
    pub enabled: bool,
    pub keybinding: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunParams {
    id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommandParams {
    command: String,
    #[serde(default)]
    args: Value,
    /// When given, the command must belong to this plugin (a sandboxed panel runs only its
    /// own plugin's commands).
    #[serde(default)]
    plugin: Option<PluginId>,
}

#[derive(Debug)]
pub struct Menus {
    menus: Arc<MenuRegistry>,
    commands: Arc<CommandRegistry>,
    translations: Arc<Translations>,
    /// Owns the platform's commands.
    _scope: Arc<Scope>,
    listeners: Listeners,
}

/// What `when` conditions and commands see for `window`.
pub fn context(window: &str) -> HashMap<String, Value> {
    let kind = if window.starts_with(PROJECT_WINDOW_PREFIX) {
        "project"
    } else {
        "welcome"
    };
    HashMap::from([
        ("os".to_string(), json!(std::env::consts::OS)),
        ("window.label".to_string(), json!(window)),
        ("window.kind".to_string(), json!(kind)),
    ])
}

/// The window a command runs for.
fn window_of(context: &dyn ContextKeys) -> Result<String> {
    context
        .get("window.label")
        .and_then(|label| label.as_str().map(ToString::to_string))
        .ok_or_else(|| Error::new("menu.window.unknown"))
}

impl Menus {
    pub fn new(
        translations: Arc<Translations>,
        projects: Arc<Projects>,
        documents: Arc<Documents>,
        windows: Arc<Windows>,
    ) -> Result<Self> {
        let menus = Arc::new(MenuRegistry::new());
        let commands = CommandRegistry::new();
        let scope = Scope::root("platform-menus");
        let platform = PluginId::parse(PLATFORM)?;
        platform_menus(&menus, &platform)?;

        let opener = Arc::clone(&projects);
        let closer = Arc::clone(&projects);
        commands.register(OPEN_PROJECT, &platform, &scope, None, move |_, _| {
            let project = opener.pick_and_open()?;
            Ok(json!({ "project": project }))
        })?;
        commands.register(CLOSE_WINDOW, &platform, &scope, None, move |context, _| {
            let window = window_of(context)?;
            closer.shell().close_window(&window)?;
            Ok(Value::Null)
        })?;
        let picker = Arc::clone(&projects);
        let opener_windows = Arc::clone(&windows);
        commands.register(OPEN_FILE, &platform, &scope, None, move |context, _| {
            let window = window_of(context)?;
            let directory = picker.shell().project_of(&window);
            let Some(path) = picker.shell().pick_file(directory.as_deref()) else {
                return Ok(Value::Null);
            };
            let path = path.display().to_string();
            opener_windows.notify(&window, EDITOR_OPEN, json!({ "path": path }));
            Ok(json!({ "path": path }))
        })?;
        for (id, command) in EDITOR_COMMANDS {
            let windows = Arc::clone(&windows);
            commands.register(id, &platform, &scope, None, move |context, _| {
                let window = window_of(context)?;
                windows.notify(&window, EDITOR_COMMAND, json!({ "command": command }));
                Ok(Value::Null)
            })?;
        }
        let search_windows = Arc::clone(&windows);
        commands.register(
            SEARCH_EVERYWHERE,
            &platform,
            &scope,
            None,
            move |context, _| {
                let window = window_of(context)?;
                search_windows.notify(&window, SEARCH_OPEN, Value::Null);
                Ok(Value::Null)
            },
        )?;
        let find_windows = Arc::clone(&windows);
        commands.register(FIND_IN_FILES, &platform, &scope, None, move |context, _| {
            let window = window_of(context)?;
            find_windows.notify(&window, FIND_IN_FILES_OPEN, Value::Null);
            Ok(Value::Null)
        })?;
        let plugins_windows = Arc::clone(&windows);
        commands.register(OPEN_PLUGINS, &platform, &scope, None, move |context, _| {
            let window = window_of(context)?;
            plugins_windows.notify(&window, PLUGINS_OPEN, Value::Null);
            Ok(Value::Null)
        })?;
        let settings_windows = Arc::clone(&windows);
        commands.register(OPEN_SETTINGS, &platform, &scope, None, move |context, _| {
            let window = window_of(context)?;
            settings_windows.notify(&window, SETTINGS_OPEN, Value::Null);
            Ok(Value::Null)
        })?;
        for (id, preview) in [(PREVIEW_FILE, true), (OPEN_FILE_ITEM, false)] {
            let windows = Arc::clone(&windows);
            commands.register(id, &platform, &scope, None, move |context, args| {
                let window = window_of(context)?;
                let item = &args["item"];
                // Folders have nothing to show in an editor.
                if item["kind"] == "dir" {
                    return Ok(Value::Null);
                }
                let path = item["path"]
                    .as_str()
                    .ok_or_else(|| Error::new("menu.item.no-path"))?;
                windows.notify(
                    &window,
                    EDITOR_OPEN,
                    json!({ "path": path, "preview": preview }),
                );
                Ok(Value::Null)
            })?;
        }
        commands.register(SAVE_ALL, &platform, &scope, None, move |_, _| {
            Ok(json!({ "saved": documents.save_all()? }))
        })?;
        let quitter = Arc::clone(&projects);
        commands.register(QUIT, &platform, &scope, None, move |_, _| {
            quitter.shell().quit();
            Ok(Value::Null)
        })?;

        Ok(Self {
            menus,
            commands,
            translations,
            _scope: scope,
            listeners: Listeners::default(),
        })
    }

    pub fn registry(&self) -> &Arc<MenuRegistry> {
        &self.menus
    }

    /// The main menu of `window`, its texts translated.
    pub fn main_menu(&self, window: &str) -> Vec<MenuNode> {
        let nodes = self
            .menus
            .resolve(MAIN_MENU, &context(window), &self.commands);
        let mut messages: BTreeMap<PluginId, BTreeMap<String, String>> = BTreeMap::new();
        translate(nodes, &mut |plugin, key| {
            messages
                .entry(plugin.clone())
                .or_insert_with(|| self.translations.messages(plugin))
                .get(key)
                .cloned()
                .unwrap_or_else(|| key.to_string())
        })
    }

    /// Every action of `window`'s main menu that runs a command, its text translated and the
    /// menus leading to it (`File › Open…`), for search.
    pub fn searchable_actions(&self, window: &str) -> Vec<SearchableAction> {
        fn walk(nodes: &[MenuNode], path: &mut Vec<String>, out: &mut Vec<SearchableAction>) {
            for node in nodes {
                match node {
                    MenuNode::Action {
                        id,
                        text,
                        role: None,
                        enabled,
                        keybinding,
                        ..
                    } => out.push(SearchableAction {
                        id: id.clone(),
                        text: text.clone(),
                        location: path.join(" › "),
                        enabled: *enabled,
                        keybinding: keybinding.clone(),
                    }),
                    MenuNode::Submenu { text, children, .. } => {
                        path.push(text.clone());
                        walk(children, path, out);
                        path.pop();
                    }
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.main_menu(window), &mut Vec::new(), &mut out);
        out
    }

    /// A platform message in the active language, `{app}` replaced by `app`.
    pub fn platform_text(&self, key: &str, app: &str) -> String {
        let messages = PluginId::parse(PLATFORM)
            .map(|platform| self.translations.messages(&platform))
            .unwrap_or_default();
        messages
            .get(key)
            .map_or_else(|| key.to_string(), |text| text.replace("{app}", app))
    }

    /// Runs the command of action `id` for `window`. Role actions are not run here.
    pub fn run(&self, window: &str, id: &str) -> Result<Value> {
        let action = self
            .menus
            .action(id)
            .ok_or_else(|| Error::new("menu.action.not-found").with("action", id))?;
        if action.role.is_some() {
            return Err(Error::new("menu.action.has-role").with("action", id));
        }
        self.commands
            .execute(&action.command, &context(window), Value::Null)
    }

    /// Runs `command` for `window`; with `owner`, only if that plugin registered it.
    pub fn run_command(
        &self,
        window: &str,
        command: &str,
        args: Value,
        owner: Option<&PluginId>,
    ) -> Result<Value> {
        if let Some(owner) = owner {
            let info = self
                .commands
                .info(command)
                .ok_or_else(|| Error::new("command.not-found").with("command", command))?;
            if &info.plugin != owner {
                return Err(Error::new("command.not-owned")
                    .with("command", command)
                    .with("plugin", owner.as_str()));
            }
        }
        self.commands.execute(command, &context(window), args)
    }

    /// Tells the session behind `endpoint` about future changes.
    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    /// Calls `observer` whenever the menu may look different.
    pub fn observe(&self, observer: impl Fn() + Send + Sync + 'static) {
        self.listeners.observe(observer);
    }

    /// Tells sessions and observers that the menu may look different.
    pub fn changed(&self) {
        self.listeners.notify(CHANGED, Value::Null);
    }

    /// Adds the `menus/*` and `actions/*` methods of the session of `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("menus/main", move |_params, _context| {
            to_value(&this.main_menu(&label))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("actions/run", move |params, _context| {
            let params: RunParams = from_value(params)?;
            this.run(&label, &params.id)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("commands/run", move |params, _context| {
            let params: CommandParams = from_value(params)?;
            this.run_command(&label, &params.command, params.args, params.plugin.as_ref())
        })?;
        Ok(())
    }
}

fn translate(
    nodes: Vec<MenuNode>,
    text: &mut dyn FnMut(&PluginId, &str) -> String,
) -> Vec<MenuNode> {
    nodes
        .into_iter()
        .map(|node| match node {
            MenuNode::Action {
                id,
                plugin,
                text: key,
                role,
                enabled,
                keybinding,
            } => MenuNode::Action {
                text: text(&plugin, &key),
                id,
                plugin,
                role,
                enabled,
                keybinding,
            },
            MenuNode::Submenu {
                id,
                plugin,
                text: key,
                children,
            } => MenuNode::Submenu {
                text: text(&plugin, &key),
                children: translate(children, text),
                id,
                plugin,
            },
            MenuNode::Separator => MenuNode::Separator,
        })
        .collect()
}

struct Entry<'a> {
    id: &'a str,
    text: &'a str,
    command: &'a str,
    role: Option<&'a str>,
    when: Option<&'a str>,
    keybinding: Option<&'a str>,
    group: &'a str,
}

const fn command(id: &'static str, text: &'static str, command: &'static str) -> Entry<'static> {
    Entry {
        id,
        text,
        command,
        role: None,
        when: None,
        keybinding: None,
        group: "",
    }
}

const fn role(id: &'static str, text: &'static str, role: &'static str) -> Entry<'static> {
    Entry {
        id,
        text,
        command: "",
        role: Some(role),
        when: None,
        keybinding: None,
        group: "",
    }
}

impl<'a> Entry<'a> {
    const fn keys(mut self, keybinding: &'a str) -> Self {
        self.keybinding = Some(keybinding);
        self
    }

    const fn when(mut self, when: &'a str) -> Self {
        self.when = Some(when);
        self
    }

    const fn in_group(mut self, group: &'a str) -> Self {
        self.group = group;
        self
    }
}

/// The platform's menus: `(id, text key, popup, placement)` for groups, then the actions.
fn platform_menus(menus: &MenuRegistry, platform: &PluginId) -> Result<()> {
    let groups: [(&str, Option<&str>, bool, &str); 16] = [
        ("MainMenu.File", Some("menu.file"), true, "MainMenu"),
        ("MainMenu.Edit", Some("menu.edit"), true, "MainMenu"),
        (
            "MainMenu.Navigate",
            Some("menu.navigate"),
            true,
            "MainMenu@after:MainMenu.Edit",
        ),
        ("MainMenu.Window", Some("menu.window"), true, "MainMenu"),
        ("File.Open", None, false, "MainMenu.File"),
        ("File.Save", None, false, "MainMenu.File"),
        ("File.Settings", None, false, "MainMenu.File"),
        ("File.Close", None, false, "MainMenu.File"),
        ("File.Exit", None, false, "MainMenu.File@last"),
        ("Edit.History", None, false, "MainMenu.Edit"),
        ("Edit.Clipboard", None, false, "MainMenu.Edit"),
        ("Edit.Select", None, false, "MainMenu.Edit"),
        ("Edit.Find", None, false, "MainMenu.Edit"),
        ("Navigate.Search", None, false, "MainMenu.Navigate"),
        ("Window.Arrange", None, false, "MainMenu.Window"),
        ("Window.Editor", None, false, "MainMenu.Window"),
    ];
    for (id, text, popup, placement) in groups {
        menus.add_group(GroupDef {
            id: id.to_string(),
            plugin: platform.clone(),
            text: text.map(ToString::to_string),
            popup,
            when: None,
            placements: vec![Placement::parse(placement)?],
        });
    }
    let actions = [
        command("platform.openProject", "action.openProject", OPEN_PROJECT)
            .keys("CmdOrCtrl+O")
            .in_group("File.Open"),
        command("platform.openFile", "action.openFile", OPEN_FILE)
            .keys("CmdOrCtrl+Shift+O")
            .when("window.kind == 'project'")
            .in_group("File.Open@after:platform.openProject"),
        command("platform.saveAll", "action.saveAll", SAVE_ALL)
            .keys("CmdOrCtrl+S")
            .when("window.kind == 'project'")
            .in_group("File.Save"),
        command("platform.settings", "action.settings", OPEN_SETTINGS)
            .keys("CmdOrCtrl+,")
            .in_group("File.Settings"),
        command("platform.plugins", "action.plugins", OPEN_PLUGINS).in_group("File.Settings"),
        command(
            "platform.searchEverywhere",
            "action.searchEverywhere",
            SEARCH_EVERYWHERE,
        )
        .in_group("Navigate.Search"),
        command("platform.findInFiles", "action.findInFiles", FIND_IN_FILES)
            .keys("CmdOrCtrl+Shift+F")
            .when("window.kind == 'project'")
            .in_group("Edit.Find"),
        command(
            "platform.closeTab",
            "action.closeTab",
            "platform.editor.closeTab",
        )
        .keys("CmdOrCtrl+W")
        .when("window.kind == 'project'")
        .in_group("File.Close@first"),
        command(
            "platform.splitRight",
            "action.splitRight",
            "platform.editor.splitRight",
        )
        .when("window.kind == 'project'")
        .in_group("Window.Editor"),
        command(
            "platform.splitDown",
            "action.splitDown",
            "platform.editor.splitDown",
        )
        .when("window.kind == 'project'")
        .in_group("Window.Editor"),
        command("platform.closeProject", "action.closeProject", CLOSE_WINDOW)
            .when("window.kind == 'project'")
            .in_group("File.Close"),
        command("platform.quit", "action.quit", QUIT)
            .when("os != 'macos'")
            .in_group("File.Exit"),
        role("platform.undo", "action.undo", "undo").in_group("Edit.History"),
        role("platform.redo", "action.redo", "redo").in_group("Edit.History"),
        role("platform.cut", "action.cut", "cut").in_group("Edit.Clipboard"),
        role("platform.copy", "action.copy", "copy").in_group("Edit.Clipboard"),
        role("platform.paste", "action.paste", "paste").in_group("Edit.Clipboard"),
        role("platform.selectAll", "action.selectAll", "selectAll").in_group("Edit.Select"),
        role("platform.minimize", "action.minimize", "minimize").in_group("Window.Arrange"),
        role("platform.zoom", "action.zoom", "zoom").in_group("Window.Arrange"),
    ];
    for entry in actions {
        menus.add_action(ActionDef {
            id: entry.id.to_string(),
            plugin: platform.clone(),
            command: entry.command.to_string(),
            text: entry.text.to_string(),
            role: entry.role.map(ToString::to_string),
            when: entry.when.map(WhenExpr::parse).transpose()?,
            keybinding: entry.keybinding.map(ToString::to_string),
            placements: vec![Placement::parse(entry.group)?],
        });
    }
    Ok(())
}

#[cfg(test)]
#[path = "menus_test.rs"]
mod tests;
