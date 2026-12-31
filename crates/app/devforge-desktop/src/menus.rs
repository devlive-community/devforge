//! The main menu.
//!
//! The platform contributes the menus every window has (File, Edit, Window) through the same
//! action groups plugins use; plugins add to them by placing their actions. The core resolves
//! the menu for a window, with its texts in the active language: macOS shows it as the native
//! menu bar, the other systems draw it in the window's title bar. Choosing an entry runs its
//! command in the context of that window; entries with a role (copy, minimize, …) are carried
//! out by whoever draws the menu.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

use devforge_base::{Error, PluginId, Result};
use devforge_core::{
    ActionDef, CommandRegistry, Conflict, ContextKeys, GroupDef, KeyOs, KeySequence, Keymap,
    MenuNode, MenuRegistry, Placement, WhenExpr,
};
use devforge_ext::Scope;
use devforge_protocol::{Endpoint, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::documents::Documents;
use crate::i18n::{PLATFORM, Translations};
use crate::key_schemes::{self, KeySchemes, SchemeInfo};
use crate::keymaps::UserKeymap;
use crate::projects::PROJECT_WINDOW_PREFIX;
use crate::projects::Projects;
use crate::sessions::{Listeners, Windows, from_value, lock, to_value};
use crate::zoom::Zoom;

/// The context menu of the editor's text.
pub const EDITOR_POPUP: &str = "Editor.Popup";
/// The context menu of an editor tab.
pub const EDITOR_TAB_POPUP: &str = "EditorTab.Popup";
/// The context menu of the project view's files; its actions come from plugins.
pub const PROJECT_VIEW_POPUP: &str = "ProjectView.Popup";

/// The group holding the top-level menus.
pub const MAIN_MENU: &str = "MainMenu";

/// Sent to every session when the menu may look different (another language, new actions).
pub const CHANGED: &str = "menus/changed";

/// Commands of the platform's own actions.
pub const OPEN_PROJECT: &str = "platform.project.open";
pub const ADD_PROJECT: &str = "platform.project.add";
pub const CLOSE_WINDOW: &str = "platform.window.close";
pub const QUIT: &str = "platform.app.quit";
pub const ZOOM_IN: &str = "platform.window.zoomIn";
pub const ZOOM_OUT: &str = "platform.window.zoomOut";
pub const ZOOM_RESET: &str = "platform.window.zoomReset";
/// The action the application menu's Quit item runs.
pub const QUIT_ACTION: &str = "platform.quit";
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
/// Tells a window to show search everywhere (`{category}`: on a tab, or on all when none).
pub const SEARCH_OPEN: &str = "search/open";
/// Open search everywhere on its tab of classes, files or symbols.
const GOTO_COMMANDS: [(&str, &str); 3] = [
    ("platform.search.class", "class"),
    ("platform.search.file", "file"),
    ("platform.search.symbol", "symbol"),
];
/// Tells a window to list the files shown lately (`recent`) or the bookmarks (`bookmarks`):
/// `{list}`.
pub const VISITED_OPEN: &str = "visited/open";
/// Open the lists of places to go back to.
const VISITED_COMMANDS: [(&str, &str); 2] = [
    ("platform.visited.recentFiles", "recent"),
    ("platform.visited.bookmarks", "bookmarks"),
];
/// Lists what was copied lately, to paste one of it.
const CLIPBOARD_HISTORY: &str = "platform.clipboard.history";
/// Tells a window to show what was copied lately.
pub const CLIPBOARD_OPEN: &str = "clipboard/open";
/// Lists the problems of the project of the window it runs for.
const INSPECT_CODE: &str = "platform.inspection.run";
/// Opens find in files in the window it runs for.
pub const FIND_IN_FILES: &str = "platform.search.findInFiles";
/// The same, to replace what is found.
pub const REPLACE_IN_FILES: &str = "platform.search.replaceInFiles";
/// Tells a window to show find in files (`{ "replace": bool, "args": … }`).
pub const FIND_IN_FILES_OPEN: &str = "findInFiles/open";
/// Opens the plugin manager of the window it runs for.
pub const OPEN_PLUGINS: &str = "platform.plugins.open";
/// Tells a window to show the plugin manager.
pub const PLUGINS_OPEN: &str = "plugins/open";
/// Opens the license dialog of the window.
pub const OPEN_LICENSE: &str = "platform.license.open";
pub const CHECK_UPDATES: &str = "platform.update.check";
/// Import settings and the keymap from a file, or export them to one.
pub const IMPORT_SETTINGS: &str = "platform.settings.import";
pub const EXPORT_SETTINGS: &str = "platform.settings.export";
/// Tells a window to import or export settings (`{ "export": bool }`).
pub const SETTINGS_TRANSFER: &str = "settings/transfer";

/// Commands that open a file of an item (`{ "item": { "path": … } }`) in the window's editors.
pub const PREVIEW_FILE: &str = "platform.editor.preview";
pub const OPEN_FILE_ITEM: &str = "platform.editor.open";

/// Tells a window to act on what runs (`{ "command": "run" }`, …).
pub const RUN_COMMAND: &str = "run/command";

/// Commands the window's run console carries out: (command id, what the page is told).
const RUN_COMMANDS: [(&str, &str); 20] = [
    ("platform.run.run", "run"),
    ("platform.run.runFile", "runFile"),
    ("platform.run.debugFile", "debugFile"),
    ("platform.run.stop", "stop"),
    ("platform.run.edit", "edit"),
    ("platform.run.debug", "debug"),
    ("platform.build.build", "build"),
    ("platform.build.module", "module"),
    ("platform.build.rebuild", "rebuild"),
    ("platform.build.clean", "clean"),
    ("platform.build.check", "check"),
    ("platform.debug.resume", "resume"),
    ("platform.debug.startOrResume", "startOrResume"),
    ("platform.debug.pause", "pause"),
    ("platform.debug.stepOver", "stepOver"),
    ("platform.debug.stepInto", "stepInto"),
    ("platform.debug.stepOut", "stepOut"),
    ("platform.debug.reload", "reload"),
    ("platform.debug.toggleBreakpoint", "toggleBreakpoint"),
    ("platform.run.paste", "paste"),
];

/// Hands a window a command of a plugin's UI modules (`{plugin, command, args}`): a menu
/// action of the plugin named it (`<plugin>.<name>`) and no code registered it. When the
/// command is `<plugin>.<window>.<name>` and `<plugin>.<window>` is a tool window of the
/// plugin, the page opens that window first, so that its module is there to take it.
pub const PLUGIN_COMMAND: &str = "plugin/command";

/// Tells a window to act on its editors (`{ "command": "closeTab" }`, …).
pub const EDITOR_COMMAND: &str = "editor/command";

/// The editor command that saves again once typing still on its way to the core has arrived.
const SAVE_UNSENT: &str = "saveUnsent";

/// Tells a window to act on a file of its project view (`{ "command": "rename", "args": … }`):
/// it asks the user (a name, a confirmation), then calls `files/*`.
pub const FILE_COMMAND: &str = "files/command";

/// Commands the window's file dialogs carry out: (command id, what the page is told).
const FILE_COMMANDS: [(&str, &str); 10] = [
    ("platform.files.newFile", "newFile"),
    ("platform.files.newFolder", "newFolder"),
    ("platform.files.rename", "rename"),
    ("platform.files.delete", "delete"),
    ("platform.files.move", "move"),
    ("platform.files.cut", "cut"),
    ("platform.files.copy", "copy"),
    ("platform.files.paste", "paste"),
    // Files dragged onto a folder: `{items, target}`.
    ("platform.files.drop", "drop"),
    ("platform.files.reveal", "reveal"),
];

/// Tells a window's page to carry out a role, such as undoing in what has the focus.
const PAGE_ROLE: &str = "menus/role";

/// Commands the window's editors carry out: (command id, what the page is told).
const EDITOR_COMMANDS: [(&str, &str); 81] = [
    ("platform.editor.find", "find"),
    ("platform.editor.replace", "replace"),
    ("platform.editor.findNext", "findNext"),
    ("platform.editor.findPrevious", "findPrevious"),
    ("platform.editor.gotoLine", "gotoLine"),
    ("platform.editor.macroRecord", "macroRecord"),
    ("platform.editor.macroPlay", "macroPlay"),
    ("platform.editor.macros", "macros"),
    ("platform.editor.focusMode", "focusMode"),
    ("platform.editor.previewMarkdown", "previewMarkdown"),
    ("platform.editor.previewEditor", "previewEditor"),
    ("platform.editor.previewBeside", "previewBeside"),
    ("platform.editor.previewBelow", "previewBelow"),
    ("platform.editor.previewOnly", "previewOnly"),
    ("platform.editor.previewDefault", "previewDefault"),
    ("platform.editor.compareWithFile", "compareWithFile"),
    (
        "platform.editor.compareWithClipboard",
        "compareWithClipboard",
    ),
    ("platform.editor.compareWithFolder", "compareWithFolder"),
    ("platform.editor.newScratch", "newScratch"),
    ("platform.editor.scratches", "scratches"),
    ("platform.editor.closeTab", "closeTab"),
    ("platform.editor.closeOtherTabs", "closeOtherTabs"),
    ("platform.editor.closeTabsToRight", "closeTabsToRight"),
    ("platform.editor.closeAllTabs", "closeAllTabs"),
    ("platform.editor.reopenClosedTab", "reopenClosedTab"),
    ("platform.editor.copyPath", "copyPath"),
    ("platform.editor.codePicture", "codePicture"),
    ("platform.editor.openWith", "openWith"),
    ("platform.editor.selectInProject", "selectInProject"),
    ("platform.editor.splitRight", "splitRight"),
    ("platform.editor.splitDown", "splitDown"),
    ("platform.editor.expandSelection", "expandSelection"),
    ("platform.editor.shrinkSelection", "shrinkSelection"),
    (
        "platform.editor.selectNextOccurrence",
        "selectNextOccurrence",
    ),
    ("platform.editor.toggleComment", "toggleComment"),
    ("platform.editor.toggleBlockComment", "toggleBlockComment"),
    ("platform.editor.duplicateLine", "duplicateLine"),
    ("platform.editor.deleteLine", "deleteLine"),
    ("platform.editor.moveLineUp", "moveLineUp"),
    ("platform.editor.moveLineDown", "moveLineDown"),
    ("platform.editor.joinLines", "joinLines"),
    ("platform.editor.sortLines", "sortLines"),
    ("platform.editor.uniqueLines", "uniqueLines"),
    ("platform.editor.toggleCase", "toggleCase"),
    ("platform.editor.switchNaming", "switchNaming"),
    ("platform.editor.fileStructure", "fileStructure"),
    ("platform.editor.toggleBookmark", "toggleBookmark"),
    ("platform.editor.reformatCode", "reformatCode"),
    ("platform.editor.quickFixes", "quickFixes"),
    ("platform.editor.generate", "generate"),
    ("platform.editor.surroundWith", "surroundWith"),
    ("platform.editor.gotoDeclaration", "gotoDeclaration"),
    ("platform.editor.gotoImplementation", "gotoImplementation"),
    ("platform.editor.gotoTypeDeclaration", "gotoTypeDeclaration"),
    ("platform.editor.findUsages", "findUsages"),
    ("platform.editor.typeHierarchy", "typeHierarchy"),
    ("platform.editor.callHierarchy", "callHierarchy"),
    ("platform.editor.quickDocumentation", "quickDocumentation"),
    ("platform.editor.parameterInfo", "parameterInfo"),
    ("platform.editor.annotate", "annotate"),
    ("platform.editor.rollbackChanges", "rollbackChanges"),
    ("platform.editor.nextChange", "nextChange"),
    ("platform.editor.previousChange", "previousChange"),
    ("platform.editor.rename", "rename"),
    ("platform.editor.move", "move"),
    ("platform.editor.inline", "inline"),
    ("platform.editor.changeSignature", "changeSignature"),
    ("platform.editor.safeDelete", "safeDelete"),
    ("platform.editor.pullUp", "pullUp"),
    ("platform.editor.pushDown", "pushDown"),
    ("platform.editor.extractVariable", "extractVariable"),
    ("platform.editor.extractConstant", "extractConstant"),
    ("platform.editor.extractField", "extractField"),
    ("platform.editor.extractParameter", "extractParameter"),
    ("platform.editor.extractMethod", "extractMethod"),
    ("platform.editor.undoRefactoring", "undoRefactoring"),
    ("platform.editor.aiEdit", "aiEdit"),
    ("platform.editor.aiExplain", "aiExplain"),
    ("platform.editor.aiDocument", "aiDocument"),
    ("platform.editor.aiFix", "aiFix"),
    ("platform.editor.aiTests", "aiTests"),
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

/// An action as the keymap page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeymapAction {
    pub id: String,
    pub plugin: PluginId,
    pub text: String,
    /// The menus it sits in, e.g. `File` or `Project View › New`; empty if in none.
    pub location: String,
    pub keybindings: Vec<String>,
    pub defaults: Vec<String>,
    pub customized: bool,
}

/// The keymap page's data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeymapView {
    /// The key schemes there are besides the platform's own keys.
    pub schemes: Vec<SchemeInfo>,
    /// The one whose keys apply; `default` for the platform's.
    pub scheme: String,
    pub actions: Vec<KeymapAction>,
    pub conflicts: Vec<Conflict>,
}

/// A key sequence the page carries out itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub sequence: String,
    pub action: String,
    /// The system's menu bar already runs it (macOS menu accelerators).
    pub native: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetKeysParams {
    action: String,
    keybindings: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResetKeysParams {
    #[serde(default)]
    action: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunParams {
    id: String,
    /// What a context menu was opened on, passed to the command.
    #[serde(default)]
    args: Value,
    /// Context keys of a context menu (`item.kind`, `editor.language`, …).
    #[serde(default)]
    context: serde_json::Map<String, Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContextMenuParams {
    menu: String,
    #[serde(default)]
    context: serde_json::Map<String, Value>,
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
    windows: Arc<Windows>,
    /// Owns the platform's commands.
    scope: Arc<Scope>,
    listeners: Listeners,
    keymap: UserKeymap,
    schemes: Arc<KeySchemes>,
    /// The scheme chosen, whether or not its plugin is here now.
    scheme: Mutex<Option<String>>,
    /// What the Quit action does for a window; quits at once until set.
    quit: Arc<std::sync::OnceLock<QuitHook>>,
}

struct QuitHook(Box<dyn Fn(&str) + Send + Sync>);

impl std::fmt::Debug for QuitHook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("QuitHook")
    }
}

static CLIENT_OS: OnceLock<String> = OnceLock::new();

/// Tells which system the windows are on, when that is not this computer. Before the menus are
/// made.
pub fn set_client_os(os: &str) {
    let _ = CLIENT_OS.set(os.to_string());
}

/// The system the user sits at, which decides the shortcuts.
fn client_os() -> &'static str {
    CLIENT_OS.get().map_or(std::env::consts::OS, String::as_str)
}

fn on_mac() -> bool {
    client_os() == "macos"
}

pub fn key_os() -> KeyOs {
    if on_mac() { KeyOs::Mac } else { KeyOs::Other }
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

/// The context of `window` with a context menu's `keys`; they cannot replace the window's own.
fn with_keys(window: &str, keys: &serde_json::Map<String, Value>) -> HashMap<String, Value> {
    let mut context = context(window);
    for (key, value) in keys {
        context.entry(key.clone()).or_insert_with(|| value.clone());
    }
    context
}

/// The window a command runs for.
fn window_of(context: &dyn ContextKeys) -> Result<String> {
    context
        .get("window.label")
        .and_then(|label| label.as_str().map(ToString::to_string))
        .ok_or_else(|| Error::new("menu.window.unknown"))
}

impl Menus {
    /// The commands the menus, keys and protocol run.
    pub fn commands(&self) -> &Arc<CommandRegistry> {
        &self.commands
    }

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
        let adder = Arc::clone(&projects);
        commands.register(ADD_PROJECT, &platform, &scope, None, move |context, _| {
            let window = window_of(context)?;
            let project = crate::window_projects::pick_and_add(&adder, &window)?;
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
            commands.register(id, &platform, &scope, None, move |context, args| {
                let window = window_of(context)?;
                // From a context menu, what it was opened on (a tab, a place in the editor).
                let message = if args.is_null() {
                    json!({ "command": command })
                } else {
                    json!({ "command": command, "args": args })
                };
                windows.notify(&window, EDITOR_COMMAND, message);
                Ok(Value::Null)
            })?;
        }
        for (id, command) in FILE_COMMANDS {
            let windows = Arc::clone(&windows);
            commands.register(id, &platform, &scope, None, move |context, args| {
                let window = window_of(context)?;
                windows.notify(
                    &window,
                    FILE_COMMAND,
                    json!({ "command": command, "args": args }),
                );
                Ok(Value::Null)
            })?;
        }
        // Entries of New made by file templates: the action id names the template, or says whose
        // templates to edit.
        for (id, command) in [
            (crate::file_templates::NEW_FROM_TEMPLATE, "newFromTemplate"),
            (crate::file_templates::EDIT_TEMPLATES, "editTemplates"),
        ] {
            let windows = Arc::clone(&windows);
            commands.register(id, &platform, &scope, None, move |context, args| {
                let window = window_of(context)?;
                let template = context
                    .get("action.id")
                    .ok_or_else(|| Error::new("files.template-unknown"))?;
                windows.notify(
                    &window,
                    FILE_COMMAND,
                    json!({ "command": command, "args": { "item": args["item"], "template": template } }),
                );
                Ok(Value::Null)
            })?;
        }
        for (id, command) in RUN_COMMANDS {
            let windows = Arc::clone(&windows);
            commands.register(id, &platform, &scope, None, move |context, _| {
                let window = window_of(context)?;
                windows.notify(&window, RUN_COMMAND, json!({ "command": command }));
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
        for (id, category) in GOTO_COMMANDS {
            let windows = Arc::clone(&windows);
            commands.register(id, &platform, &scope, None, move |context, _| {
                let window = window_of(context)?;
                windows.notify(&window, SEARCH_OPEN, json!({ "category": category }));
                Ok(Value::Null)
            })?;
        }
        for (id, list) in VISITED_COMMANDS {
            let windows = Arc::clone(&windows);
            commands.register(id, &platform, &scope, None, move |context, _| {
                let window = window_of(context)?;
                windows.notify(&window, VISITED_OPEN, json!({ "list": list }));
                Ok(Value::Null)
            })?;
        }
        let clipboard_windows = Arc::clone(&windows);
        commands.register(
            CLIPBOARD_HISTORY,
            &platform,
            &scope,
            None,
            move |context, _| {
                let window = window_of(context)?;
                clipboard_windows.notify(&window, CLIPBOARD_OPEN, Value::Null);
                Ok(Value::Null)
            },
        )?;
        let inspect_windows = Arc::clone(&windows);
        commands.register(INSPECT_CODE, &platform, &scope, None, move |context, _| {
            let window = window_of(context)?;
            inspect_windows.notify(&window, crate::inspection::OPEN, Value::Null);
            Ok(Value::Null)
        })?;
        let find_windows = Arc::clone(&windows);
        for (id, replace) in [(FIND_IN_FILES, false), (REPLACE_IN_FILES, true)] {
            let windows = Arc::clone(&find_windows);
            commands.register(id, &platform, &scope, None, move |context, args| {
                let window = window_of(context)?;
                windows.notify(
                    &window,
                    FIND_IN_FILES_OPEN,
                    json!({ "replace": replace, "args": args }),
                );
                Ok(Value::Null)
            })?;
        }
        let plugins_windows = Arc::clone(&windows);
        commands.register(OPEN_PLUGINS, &platform, &scope, None, move |context, _| {
            let window = window_of(context)?;
            plugins_windows.notify(&window, PLUGINS_OPEN, Value::Null);
            Ok(Value::Null)
        })?;
        let license_windows = Arc::clone(&windows);
        commands.register(OPEN_LICENSE, &platform, &scope, None, move |context, _| {
            let window = window_of(context)?;
            license_windows.notify(&window, crate::licensing::OPEN, Value::Null);
            Ok(Value::Null)
        })?;
        let update_windows = Arc::clone(&windows);
        commands.register(CHECK_UPDATES, &platform, &scope, None, move |context, _| {
            let window = window_of(context)?;
            update_windows.notify(&window, crate::updater::OPEN, json!({ "check": true }));
            Ok(Value::Null)
        })?;
        for (id, export) in [(IMPORT_SETTINGS, false), (EXPORT_SETTINGS, true)] {
            let windows = Arc::clone(&windows);
            commands.register(id, &platform, &scope, None, move |context, _| {
                let window = window_of(context)?;
                windows.notify(&window, SETTINGS_TRANSFER, json!({ "export": export }));
                Ok(Value::Null)
            })?;
        }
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
        let saver_windows = Arc::clone(&windows);
        commands.register(SAVE_ALL, &platform, &scope, None, move |_, _| {
            // First, so that a page whose last typing is not here yet still has it unsent when
            // it hears this: it then saves once more.
            saver_windows.notify_all(EDITOR_COMMAND, json!({ "command": SAVE_UNSENT }));
            Ok(json!({ "saved": documents.save_all()? }))
        })?;
        let quitter = Arc::clone(&projects);
        let quit: Arc<std::sync::OnceLock<QuitHook>> = Arc::default();
        let hook = Arc::clone(&quit);
        commands.register(QUIT, &platform, &scope, None, move |context, _| {
            match hook.get() {
                Some(hook) => (hook.0)(&window_of(context)?),
                None => quitter.shell().quit(),
            }
            Ok(Value::Null)
        })?;

        Ok(Self {
            menus,
            commands,
            translations,
            windows,
            scope,
            quit,
            listeners: Listeners::default(),
            keymap: UserKeymap::default(),
            schemes: Arc::default(),
            scheme: Mutex::default(),
        })
    }

    pub fn registry(&self) -> &Arc<MenuRegistry> {
        &self.menus
    }

    /// The main menu of `window`, its texts translated and each action showing its first
    /// effective key sequence.
    pub fn main_menu(&self, window: &str) -> Vec<MenuNode> {
        self.menu(MAIN_MENU, &context(window))
    }

    /// The context menu `menu` (a group such as [`EDITOR_POPUP`]) of `window`, with `keys`
    /// telling its `when` conditions what it was opened on.
    pub fn context_menu(
        &self,
        window: &str,
        menu: &str,
        keys: &serde_json::Map<String, Value>,
    ) -> Vec<MenuNode> {
        self.menu(menu, &with_keys(window, keys))
    }

    fn menu(&self, group: &str, context: &HashMap<String, Value>) -> Vec<MenuNode> {
        let nodes = self.menus.resolve(group, context, &self.commands);
        let keymap = self.keymap();
        let mut messages: BTreeMap<PluginId, BTreeMap<String, String>> = BTreeMap::new();
        translate(
            nodes,
            &mut |plugin, key| {
                messages
                    .entry(plugin.clone())
                    .or_insert_with(|| self.translations.messages(plugin))
                    .get(key)
                    .cloned()
                    .unwrap_or_else(|| key.to_string())
            },
            &|id| keymap.effective(id).first().map(ToString::to_string),
        )
    }

    /// Reads the user's keymap from `file` (see [`UserKeymap::load`]).
    pub fn load_keymap(&self, file: std::path::PathBuf) -> Result<()> {
        let loaded = self.keymap.load(file);
        self.changed();
        loaded
    }

    /// The user's bindings as kept (for exporting them).
    pub fn user_bindings(&self) -> std::collections::BTreeMap<String, Vec<String>> {
        self.keymap.bindings()
    }

    /// Replaces the user's bindings (when importing them).
    pub fn replace_bindings(
        &self,
        bindings: std::collections::BTreeMap<String, Vec<String>>,
    ) -> Result<()> {
        let replaced = self.keymap.replace(bindings);
        self.changed();
        replaced
    }

    /// The key schemes, for plugins to add theirs.
    pub fn schemes(&self) -> &Arc<KeySchemes> {
        &self.schemes
    }

    /// Has the keys of scheme `id` apply; the platform's own for `None` and for one no plugin
    /// contributes now.
    pub fn use_scheme(&self, id: Option<String>) {
        *lock(&self.scheme) = id;
        self.changed();
    }

    /// The defaults of every action that runs a command, by the scheme chosen, and the user's
    /// bindings.
    pub fn keymap(&self) -> Keymap {
        let os = key_os();
        let defaults = self
            .menus
            .actions()
            .into_iter()
            .filter(|action| action.role.is_none() && !action.command.is_empty())
            .map(|action| {
                let keys = action
                    .keybinding
                    .iter()
                    .filter_map(|text| KeySequence::parse(text, os).ok())
                    .collect();
                (action.id, keys)
            })
            .collect();
        let scheme = lock(&self.scheme).clone();
        let defaults = match scheme.and_then(|id| self.schemes.keys(&id)) {
            Some(keys) => key_schemes::over(defaults, &keys),
            None => defaults,
        };
        Keymap::new(defaults, self.keymap.parsed(os))
    }

    /// The menus action `id` sits in, `word` giving their names: for the actions of context menus
    /// and those the menu bar does not show now. Many plugins name an action alike.
    fn place_text(
        &self,
        id: &str,
        word: &mut dyn FnMut(&PluginId, &str) -> String,
    ) -> Option<String> {
        let place = self.menus.place(id, MAIN_MENU)?;
        let menu = match place.menu.as_str() {
            EDITOR_POPUP => Some("menu.place.editor"),
            EDITOR_TAB_POPUP => Some("menu.place.editorTab"),
            PROJECT_VIEW_POPUP => Some("menu.place.projectView"),
            _ => None,
        };
        let platform = PluginId::parse(PLATFORM).ok()?;
        let mut names: Vec<String> = menu.map(|key| word(&platform, key)).into_iter().collect();
        names.extend(place.submenus.iter().map(|(plugin, key)| word(plugin, key)));
        Some(names.join(" › "))
    }

    /// Every action that runs a command, with its bindings, for the keymap page of `window`.
    pub fn keymap_view(&self, window: &str) -> KeymapView {
        let keymap = self.keymap();
        let locations: HashMap<String, String> = self
            .searchable_actions(window)
            .into_iter()
            .map(|action| (action.id, action.location))
            .collect();
        let mut messages: BTreeMap<PluginId, BTreeMap<String, String>> = BTreeMap::new();
        let mut word = |plugin: &PluginId, key: &str| {
            messages
                .entry(plugin.clone())
                .or_insert_with(|| self.translations.messages(plugin))
                .get(key)
                .cloned()
                .unwrap_or_else(|| key.to_string())
        };
        let texts = |sequences: &[KeySequence]| sequences.iter().map(ToString::to_string).collect();
        let mut actions: Vec<KeymapAction> = self
            .menus
            .actions()
            .into_iter()
            .filter(|action| action.role.is_none() && !action.command.is_empty())
            .map(|action| {
                let location = locations.get(&action.id).cloned();
                let location = location.or_else(|| self.place_text(&action.id, &mut word));
                KeymapAction {
                    keybindings: texts(keymap.effective(&action.id)),
                    defaults: texts(keymap.defaults(&action.id)),
                    customized: keymap.is_customized(&action.id),
                    location: location.unwrap_or_default(),
                    text: word(&action.plugin, &action.text),
                    plugin: action.plugin,
                    id: action.id,
                }
            })
            .collect();
        actions.sort_by(|a, b| {
            (a.location.is_empty(), &a.location, &a.text).cmp(&(
                b.location.is_empty(),
                &b.location,
                &b.text,
            ))
        });
        let known: std::collections::HashSet<&str> =
            actions.iter().map(|action| action.id.as_str()).collect();
        // Bindings of actions that are not loaded now do not clash with anything visible.
        let conflicts = keymap
            .conflicts()
            .into_iter()
            .filter_map(|mut conflict| {
                conflict.actions.retain(|id| known.contains(id.as_str()));
                (conflict.actions.len() > 1).then_some(conflict)
            })
            .collect();
        let schemes = self.schemes.list();
        let scheme = lock(&self.scheme)
            .clone()
            .filter(|id| schemes.iter().any(|scheme| &scheme.id == id))
            .unwrap_or_else(|| key_schemes::DEFAULT.to_string());
        KeymapView {
            schemes,
            scheme,
            actions,
            conflicts,
        }
    }

    /// The key sequences `window` carries out: those of actions available there.
    pub fn bindings(&self, window: &str) -> Vec<Binding> {
        let keymap = self.keymap();
        let context = context(window);
        // macOS menu accelerators: what the menu bar shows and runs.
        let mut native: HashMap<String, String> = HashMap::new();
        if on_mac() {
            fn walk(nodes: &[MenuNode], out: &mut HashMap<String, String>) {
                for node in nodes {
                    match node {
                        MenuNode::Action {
                            id,
                            role: None,
                            keybinding: Some(keys),
                            ..
                        } => {
                            if let Some(keys) = menu_accelerator(keys) {
                                out.insert(id.clone(), keys.to_string());
                            }
                        }
                        MenuNode::Submenu { children, .. } => walk(children, out),
                        _ => {}
                    }
                }
            }
            walk(&self.main_menu(window), &mut native);
        }
        keymap
            .bindings()
            .into_iter()
            .filter(|(_, action)| {
                self.menus
                    .action(action)
                    .is_some_and(|def| def.when.as_ref().is_none_or(|when| when.evaluate(&context)))
            })
            .map(|(sequence, action)| {
                let sequence = sequence.to_string();
                Binding {
                    native: native.get(&action) == Some(&sequence),
                    sequence,
                    action,
                }
            })
            .collect()
    }

    /// Binds `action` to `keys`; binding it to its defaults forgets the user's bindings.
    pub fn set_keybindings(&self, action: &str, keys: &[String]) -> Result<()> {
        self.menus
            .action(action)
            .filter(|def| def.role.is_none())
            .ok_or_else(|| Error::new("menu.action.not-found").with("action", action))?;
        let os = key_os();
        let mut sequences = keys
            .iter()
            .map(|key| KeySequence::parse(key, os))
            .collect::<Result<Vec<_>>>()?;
        let mut seen = std::collections::HashSet::new();
        sequences.retain(|sequence| seen.insert(sequence.clone()));
        let keymap = self.keymap();
        let keys = (sequences != keymap.defaults(action))
            .then(|| sequences.iter().map(ToString::to_string).collect());
        self.keymap.set(action, keys)?;
        self.changed();
        Ok(())
    }

    /// Returns `action`, or every action, to its defaults.
    pub fn reset_keybindings(&self, action: Option<&str>) -> Result<()> {
        match action {
            Some(action) => self.keymap.set(action, None)?,
            None => self.keymap.clear()?,
        }
        self.changed();
        Ok(())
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

    /// Has the zoom actions call `hook`.
    pub fn set_zoom(
        &self,
        hook: impl Fn(Zoom) -> Result<()> + Send + Sync + 'static,
    ) -> Result<()> {
        let platform = PluginId::parse(PLATFORM)?;
        let hook = Arc::new(hook);
        for (id, zoom) in [
            (ZOOM_IN, Zoom::In),
            (ZOOM_OUT, Zoom::Out),
            (ZOOM_RESET, Zoom::Reset),
        ] {
            let hook = Arc::clone(&hook);
            self.commands
                .register(id, &platform, &self.scope, None, move |_, _| {
                    hook(zoom).map(|()| Value::Null)
                })?;
        }
        Ok(())
    }

    /// Has the Quit action call `hook` with the window it was run for (to ask first).
    pub fn set_quit(&self, hook: impl Fn(&str) + Send + Sync + 'static) {
        let _ = self.quit.set(QuitHook(Box::new(hook)));
    }

    /// Runs action `id` chosen in the system's menu bar. One with a role that got there
    /// without an item of the system's own is the page's to carry out.
    pub fn run_native(&self, window: &str, id: &str) -> Result<Value> {
        // The application menu's Quit: of the menus of a window only those of other systems
        // have one, so the action itself is not available here.
        if id == QUIT_ACTION {
            return self.commands.execute(QUIT, &context(window), Value::Null);
        }
        match self.menus.action(id).and_then(|action| action.role) {
            Some(role) => {
                self.windows
                    .notify(window, PAGE_ROLE, json!({ "role": role }));
                Ok(Value::Null)
            }
            None => self.run(window, id),
        }
    }

    /// Runs the command of action `id` for `window`. Role actions are not run here.
    pub fn run(&self, window: &str, id: &str) -> Result<Value> {
        self.run_with(window, id, Value::Null, &serde_json::Map::new())
    }

    /// Runs the command of action `id` from a context menu: with `keys` added to the context
    /// (the action must be available there) and `args`, what the menu was opened on.
    pub fn run_with(
        &self,
        window: &str,
        id: &str,
        args: Value,
        keys: &serde_json::Map<String, Value>,
    ) -> Result<Value> {
        let action = self
            .menus
            .action(id)
            .ok_or_else(|| Error::new("menu.action.not-found").with("action", id))?;
        if action.role.is_some() {
            return Err(Error::new("menu.action.has-role").with("action", id));
        }
        let mut context = with_keys(window, keys);
        // The command can tell which entry ran it (a file template's).
        context.insert("action.id".to_string(), json!(id));
        if action
            .when
            .as_ref()
            .is_some_and(|when| !when.evaluate(&context))
        {
            return Err(Error::new("menu.action.unavailable").with("action", id));
        }
        if action.is_for_ui(&self.commands) {
            self.windows.notify(
                window,
                PLUGIN_COMMAND,
                json!({ "plugin": action.plugin, "command": action.command, "args": args }),
            );
            return Ok(Value::Null);
        }
        self.commands.execute(&action.command, &context, args)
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
        router.request("menus/context", move |params, _context| {
            let params: ContextMenuParams = from_value(params)?;
            to_value(&this.context_menu(&label, &params.menu, &params.context))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("actions/run", move |params, _context| {
            let params: RunParams = from_value(params)?;
            this.run_with(&label, &params.id, params.args, &params.context)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("keymap/get", move |_params, _context| {
            to_value(&this.keymap_view(&label))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("keymap/bindings", move |_params, _context| {
            to_value(&this.bindings(&label))
        })?;
        let this = Arc::clone(self);
        router.request("keymap/set", move |params, _context| {
            let params: SetKeysParams = from_value(params)?;
            this.set_keybindings(&params.action, &params.keybindings)?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("keymap/reset", move |params, _context| {
            let params: ResetKeysParams = from_value(params)?;
            this.reset_keybindings(params.action.as_deref())?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("commands/run", move |params, _context| {
            let params: CommandParams = from_value(params)?;
            this.run_command(&label, &params.command, params.args, params.plugin.as_ref())
        })?;
        Ok(())
    }
}

/// `keys` as the system's menu bar can show and run it: one keystroke, with a key it knows.
/// Chords and other keys are left to the page.
pub fn menu_accelerator(keys: &str) -> Option<&str> {
    (!keys.contains(' ') && !keys.ends_with("Plus")).then_some(keys)
}

fn translate(
    nodes: Vec<MenuNode>,
    text: &mut dyn FnMut(&PluginId, &str) -> String,
    keys: &dyn Fn(&str) -> Option<String>,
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
                icon,
            } => MenuNode::Action {
                text: text(&plugin, &key),
                // Role actions are the system's; their keys stay as declared.
                keybinding: if role.is_some() {
                    keybinding
                } else {
                    keys(&id)
                },
                id,
                plugin,
                role,
                enabled,
                icon,
            },
            MenuNode::Submenu {
                id,
                plugin,
                text: key,
                children,
            } => MenuNode::Submenu {
                text: text(&plugin, &key),
                children: translate(children, text, keys),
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
    icon: Option<&'a str>,
    /// More places it shows: context menus.
    also: &'a [&'a str],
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
        icon: None,
        also: &[],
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
        icon: None,
        also: &[],
    }
}

impl<'a> Entry<'a> {
    const fn icon(mut self, icon: &'a str) -> Self {
        self.icon = Some(icon);
        self
    }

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

    const fn also_in(mut self, groups: &'a [&'a str]) -> Self {
        self.also = groups;
        self
    }
}

/// The icon context menus show beside an action of the platform.
fn icon_of(id: &str) -> Option<&'static str> {
    Some(match id.strip_prefix("platform.")? {
        "runFile" => "run",
        "debugFile" => "debug",
        "cut" | "cutFile" => "cut",
        "copy" | "copyFile" => "copy",
        "copyPath" => "copy-path",
        "paste" | "pasteFile" => "paste",
        "pasteFromHistory" => "history",
        "rename" | "renameFile" => "rename",
        "deleteFile" | "safeDelete" => "delete",
        "move" | "moveFile" => "move",
        "reformatCode" => "format",
        "generate" => "generate",
        "gotoDeclaration" => "go-to",
        "findUsages" | "findInFolder" => "search",
        "annotate" => "annotate",
        "rollbackChanges" => "rollback",
        "compareWithClipboard" | "compareWithFile" | "compareWithFolder" => "compare",
        "splitRight" => "split-right",
        "splitDown" => "split-down",
        "closeTab" => "close",
        "openWith" => "open-with",
        "revealFile" | "selectInProject" => "locate",
        "codePicture" => "file-image",
        "aiExplain" | "aiTests" | "aiDocument" | "aiEdit" | "aiFix" => "sparkles",
        _ => return None,
    })
}

/// The platform's menus: `(id, text key, popup, placement)` for groups, then the actions.
fn platform_menus(menus: &MenuRegistry, platform: &PluginId) -> Result<()> {
    let groups: [(&str, Option<&str>, bool, &str); 61] = [
        ("MainMenu.File", Some("menu.file"), true, "MainMenu"),
        ("MainMenu.Edit", Some("menu.edit"), true, "MainMenu"),
        (
            "MainMenu.Navigate",
            Some("menu.navigate"),
            true,
            "MainMenu@after:MainMenu.Edit",
        ),
        (
            "MainMenu.Refactor",
            Some("menu.refactor"),
            true,
            "MainMenu@after:MainMenu.Navigate",
        ),
        (
            "MainMenu.Run",
            Some("menu.run"),
            true,
            "MainMenu@after:MainMenu.Refactor",
        ),
        // Filled by version control plugins.
        (
            "MainMenu.Vcs",
            Some("menu.vcs"),
            true,
            "MainMenu@after:MainMenu.Run",
        ),
        ("Refactor.Rename", None, false, "MainMenu.Refactor"),
        (
            "Refactor.Extract",
            Some("menu.extract"),
            true,
            "MainMenu.Refactor@after:Refactor.Rename",
        ),
        ("Refactor.History", None, false, "MainMenu.Refactor"),
        ("MainMenu.Window", Some("menu.window"), true, "MainMenu"),
        ("Run.Run", None, false, "MainMenu.Run"),
        ("Run.Build", None, false, "MainMenu.Run"),
        ("Run.Debug", None, false, "MainMenu.Run"),
        ("Run.Breakpoints", None, false, "MainMenu.Run"),
        ("Run.Configurations", None, false, "MainMenu.Run"),
        ("File.Open", None, false, "MainMenu.File"),
        ("File.Scratch", None, false, "MainMenu.File"),
        ("File.Save", None, false, "MainMenu.File"),
        ("File.Settings", None, false, "MainMenu.File"),
        ("File.Close", None, false, "MainMenu.File"),
        ("File.Exit", None, false, "MainMenu.File@last"),
        ("Edit.History", None, false, "MainMenu.Edit"),
        ("Edit.Clipboard", None, false, "MainMenu.Edit"),
        ("Edit.Select", None, false, "MainMenu.Edit"),
        ("Edit.Line", None, false, "MainMenu.Edit"),
        ("Edit.Find", None, false, "MainMenu.Edit"),
        ("Edit.Format", None, false, "MainMenu.Edit"),
        ("Edit.Compare", None, false, "MainMenu.Edit"),
        (
            "Edit.Text",
            Some("menu.text"),
            true,
            "MainMenu.Edit@after:Edit.Line",
        ),
        (
            "Edit.Ai",
            Some("menu.ai"),
            true,
            "MainMenu.Edit@after:Edit.Format",
        ),
        (
            "Edit.Macros",
            Some("menu.macros"),
            true,
            "MainMenu.Edit@after:Edit.Ai",
        ),
        ("Navigate.Search", None, false, "MainMenu.Navigate"),
        ("Navigate.Visited", None, false, "MainMenu.Navigate"),
        ("Navigate.Code", None, false, "MainMenu.Navigate"),
        ("Navigate.Changes", None, false, "MainMenu.Navigate"),
        ("Window.Arrange", None, false, "MainMenu.Window"),
        ("Window.Editor", None, false, "MainMenu.Window"),
        (
            "Window.Preview",
            Some("menu.preview"),
            true,
            "MainMenu.Window@after:Window.Editor",
        ),
        ("Window.View", None, false, "MainMenu.Window"),
        ("Window.Zoom", None, false, "MainMenu.Window"),
        // The editor's context menu.
        ("Editor.Popup.Clipboard", None, false, EDITOR_POPUP),
        ("Editor.Popup.Navigate", None, false, EDITOR_POPUP),
        (
            "Editor.Popup.Refactor",
            Some("menu.refactor"),
            true,
            EDITOR_POPUP,
        ),
        (
            "Editor.Popup.Refactor.Extract",
            Some("menu.extract"),
            true,
            "Editor.Popup.Refactor",
        ),
        ("Editor.Popup.Code", None, false, EDITOR_POPUP),
        ("Editor.Popup.Ai", Some("menu.ai"), true, EDITOR_POPUP),
        ("Editor.Popup.Run", None, false, EDITOR_POPUP),
        ("Editor.Popup.Vcs", None, false, EDITOR_POPUP),
        // An editor tab's.
        ("EditorTab.Popup.Close", None, false, EDITOR_TAB_POPUP),
        ("EditorTab.Popup.Path", None, false, EDITOR_TAB_POPUP),
        ("EditorTab.Popup.Split", None, false, EDITOR_TAB_POPUP),
        // The project view's: plugins fill New, Edit, Refactor, Run and Vcs.
        (
            "ProjectView.Popup.New",
            Some("menu.new"),
            true,
            PROJECT_VIEW_POPUP,
        ),
        // The submenus of languages with several kinds of files and the user's own
        // templates, then single kinds of files: the longest part, so it comes last.
        (
            "ProjectView.Popup.New.Languages",
            None,
            false,
            "ProjectView.Popup.New",
        ),
        // The user's own templates.
        (
            "ProjectView.Popup.New.Own",
            None,
            false,
            "ProjectView.Popup.New",
        ),
        (
            "ProjectView.Popup.New.Files",
            None,
            false,
            "ProjectView.Popup.New@last",
        ),
        ("ProjectView.Popup.Edit", None, false, PROJECT_VIEW_POPUP),
        (
            "ProjectView.Popup.Refactor",
            Some("menu.refactor"),
            true,
            PROJECT_VIEW_POPUP,
        ),
        ("ProjectView.Popup.Path", None, false, PROJECT_VIEW_POPUP),
        ("ProjectView.Popup.Run", None, false, PROJECT_VIEW_POPUP),
        // What is in the libraries of the project can only be looked at.
        (
            "ProjectView.Library.Path",
            None,
            false,
            crate::libraries::MENU,
        ),
        ("ProjectView.Popup.Vcs", None, false, PROJECT_VIEW_POPUP),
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
        command("platform.addProject", "action.addProject", ADD_PROJECT)
            .when("window.kind == 'project'")
            .in_group("File.Open@after:platform.openProject"),
        command("platform.openFile", "action.openFile", OPEN_FILE)
            .keys("CmdOrCtrl+Shift+O")
            .when("window.kind == 'project'")
            .in_group("File.Open@after:platform.addProject"),
        command(
            "platform.newScratch",
            "action.newScratch",
            "platform.editor.newScratch",
        )
        .when("window.kind == 'project'")
        .in_group("File.Scratch"),
        command(
            "platform.scratches",
            "action.scratches",
            "platform.editor.scratches",
        )
        .when("window.kind == 'project'")
        .in_group("File.Scratch"),
        // The file of the tab, or the item, a context menu was opened on; else the active
        // editor's, or what is selected in it.
        command(
            "platform.openWith",
            "action.openWith",
            "platform.editor.openWith",
        )
        .when("window.kind == 'project' && item.kind != 'dir'")
        .in_group("EditorTab.Popup.Path@first")
        .also_in(&[
            "ProjectView.Popup.Path@first",
            "ProjectView.Library.Path@first",
        ]),
        command(
            "platform.compareWithFile",
            "action.compareWithFile",
            "platform.editor.compareWithFile",
        )
        .when("window.kind == 'project' && item.kind != 'dir'")
        .in_group("Edit.Compare")
        .also_in(&["EditorTab.Popup.Path", "ProjectView.Popup.Path"]),
        command(
            "platform.compareWithClipboard",
            "action.compareWithClipboard",
            "platform.editor.compareWithClipboard",
        )
        .when("window.kind == 'project' && item.kind != 'dir'")
        .in_group("Edit.Compare")
        .also_in(&[
            "Editor.Popup.Clipboard@after:platform.paste",
            "EditorTab.Popup.Path",
            "ProjectView.Popup.Path",
        ]),
        // The folder a context menu was opened on, else the project's.
        command(
            "platform.compareWithFolder",
            "action.compareWithFolder",
            "platform.editor.compareWithFolder",
        )
        .when("window.kind == 'project' && item.kind != 'file'")
        .in_group("Edit.Compare")
        .also_in(&["ProjectView.Popup.Path"]),
        command("platform.saveAll", "action.saveAll", SAVE_ALL)
            .keys("CmdOrCtrl+S")
            .when("window.kind == 'project'")
            .in_group("File.Save"),
        command("platform.settings", "action.settings", OPEN_SETTINGS)
            .keys("CmdOrCtrl+,")
            .in_group("File.Settings"),
        command("platform.plugins", "action.plugins", OPEN_PLUGINS).in_group("File.Settings"),
        command("platform.license", "action.license", OPEN_LICENSE).in_group("File.Settings"),
        command("platform.updates", "action.checkUpdates", CHECK_UPDATES).in_group("File.Settings"),
        command(
            "platform.importSettings",
            "action.importSettings",
            IMPORT_SETTINGS,
        )
        .in_group("File.Settings"),
        command(
            "platform.exportSettings",
            "action.exportSettings",
            EXPORT_SETTINGS,
        )
        .in_group("File.Settings"),
        command(
            "platform.searchEverywhere",
            "action.searchEverywhere",
            SEARCH_EVERYWHERE,
        )
        .in_group("Navigate.Search"),
        command(
            "platform.gotoClass",
            "action.gotoClass",
            "platform.search.class",
        )
        .keys("CmdOrCtrl+N")
        .when("window.kind == 'project'")
        .in_group("Navigate.Search"),
        command(
            "platform.gotoFile",
            "action.gotoFile",
            "platform.search.file",
        )
        .keys("CmdOrCtrl+Shift+N")
        .when("window.kind == 'project'")
        .in_group("Navigate.Search"),
        command(
            "platform.gotoSymbol",
            "action.gotoSymbol",
            "platform.search.symbol",
        )
        .keys("CmdOrCtrl+Alt+Shift+N")
        .when("window.kind == 'project'")
        .in_group("Navigate.Search"),
        command("platform.find", "action.find", "platform.editor.find")
            .keys("CmdOrCtrl+F")
            .when("window.kind == 'project'")
            .in_group("Edit.Find"),
        command(
            "platform.replace",
            "action.replace",
            "platform.editor.replace",
        )
        .keys("CmdOrCtrl+R")
        .when("window.kind == 'project'")
        .in_group("Edit.Find"),
        command(
            "platform.findNext",
            "action.findNext",
            "platform.editor.findNext",
        )
        .keys(if on_mac() { "CmdOrCtrl+G" } else { "F3" })
        .when("window.kind == 'project'")
        .in_group("Edit.Find"),
        command(
            "platform.findPrevious",
            "action.findPrevious",
            "platform.editor.findPrevious",
        )
        .keys(if on_mac() {
            "CmdOrCtrl+Shift+G"
        } else {
            "Shift+F3"
        })
        .when("window.kind == 'project'")
        .in_group("Edit.Find"),
        command("platform.findInFiles", "action.findInFiles", FIND_IN_FILES)
            .keys("CmdOrCtrl+Shift+F")
            .when("window.kind == 'project'")
            .in_group("Edit.Find"),
        command(
            "platform.replaceInFiles",
            "action.replaceInFiles",
            REPLACE_IN_FILES,
        )
        .keys("CmdOrCtrl+Shift+R")
        .when("window.kind == 'project'")
        .in_group("Edit.Find"),
        command(
            "platform.findInFolder",
            "action.findInFolder",
            FIND_IN_FILES,
        )
        .when("window.kind == 'project' && item.kind == 'dir'")
        .in_group("ProjectView.Popup.Path"),
        command(
            "platform.expandSelection",
            "action.expandSelection",
            "platform.editor.expandSelection",
        )
        .keys("Alt+Up")
        .when("window.kind == 'project'")
        .in_group("Edit.Select@after:platform.selectAll"),
        command(
            "platform.shrinkSelection",
            "action.shrinkSelection",
            "platform.editor.shrinkSelection",
        )
        .keys("Alt+Down")
        .when("window.kind == 'project'")
        .in_group("Edit.Select@after:platform.expandSelection"),
        command(
            "platform.selectNextOccurrence",
            "action.selectNextOccurrence",
            "platform.editor.selectNextOccurrence",
        )
        .keys(if on_mac() { "Ctrl+G" } else { "Alt+J" })
        .when("window.kind == 'project'")
        .in_group("Edit.Select@after:platform.shrinkSelection"),
        command(
            "platform.toggleComment",
            "action.toggleComment",
            "platform.editor.toggleComment",
        )
        .keys("CmdOrCtrl+/")
        .when("window.kind == 'project'")
        .in_group("Edit.Line"),
        command(
            "platform.toggleBlockComment",
            "action.toggleBlockComment",
            "platform.editor.toggleBlockComment",
        )
        .keys("CmdOrCtrl+Shift+/")
        .when("window.kind == 'project'")
        .in_group("Edit.Line"),
        command(
            "platform.duplicateLine",
            "action.duplicateLine",
            "platform.editor.duplicateLine",
        )
        .keys("CmdOrCtrl+D")
        .when("window.kind == 'project'")
        .in_group("Edit.Line"),
        command(
            "platform.deleteLine",
            "action.deleteLine",
            "platform.editor.deleteLine",
        )
        .keys("CmdOrCtrl+Alt+D")
        .when("window.kind == 'project'")
        .in_group("Edit.Line"),
        command(
            "platform.moveLineUp",
            "action.moveLineUp",
            "platform.editor.moveLineUp",
        )
        .keys("Alt+Shift+Up")
        .when("window.kind == 'project'")
        .in_group("Edit.Line"),
        command(
            "platform.moveLineDown",
            "action.moveLineDown",
            "platform.editor.moveLineDown",
        )
        .keys("Alt+Shift+Down")
        .when("window.kind == 'project'")
        .in_group("Edit.Line"),
        command(
            "platform.joinLines",
            "action.joinLines",
            "platform.editor.joinLines",
        )
        .keys("Ctrl+Shift+J")
        .when("window.kind == 'project'")
        .in_group("Edit.Text"),
        command(
            "platform.sortLines",
            "action.sortLines",
            "platform.editor.sortLines",
        )
        .when("window.kind == 'project'")
        .in_group("Edit.Text"),
        command(
            "platform.uniqueLines",
            "action.uniqueLines",
            "platform.editor.uniqueLines",
        )
        .when("window.kind == 'project'")
        .in_group("Edit.Text"),
        command(
            "platform.toggleCase",
            "action.toggleCase",
            "platform.editor.toggleCase",
        )
        .keys("CmdOrCtrl+Shift+U")
        .when("window.kind == 'project'")
        .in_group("Edit.Text"),
        command(
            "platform.switchNaming",
            "action.switchNaming",
            "platform.editor.switchNaming",
        )
        .when("window.kind == 'project'")
        .in_group("Edit.Text"),
        command(
            "platform.quickFixes",
            "action.quickFixes",
            "platform.editor.quickFixes",
        )
        .keys("Alt+Enter")
        .when("window.kind == 'project'")
        .in_group("Edit.Format"),
        command(
            "platform.generate",
            "action.generate",
            "platform.editor.generate",
        )
        // Ctrl+Enter on macOS, which has no Insert key and where Cmd+N is Go to Class.
        .keys(if on_mac() { "Ctrl+Enter" } else { "Alt+Insert" })
        .when("window.kind == 'project'")
        .in_group("Edit.Format")
        .also_in(&["Editor.Popup.Code@first"]),
        command(
            "platform.surroundWith",
            "action.surroundWith",
            "platform.editor.surroundWith",
        )
        .keys("CmdOrCtrl+Alt+T")
        .when("window.kind == 'project'")
        .in_group("Edit.Format")
        .also_in(&["Editor.Popup.Code"]),
        command("platform.aiEdit", "action.aiEdit", "platform.editor.aiEdit")
            .keys("CmdOrCtrl+Alt+I")
            .when("window.kind == 'project'")
            .in_group("Edit.Ai")
            .also_in(&["Editor.Popup.Ai"]),
        command(
            "platform.aiExplain",
            "action.aiExplain",
            "platform.editor.aiExplain",
        )
        .when("window.kind == 'project'")
        .in_group("Edit.Ai")
        .also_in(&["Editor.Popup.Ai"]),
        command(
            "platform.aiDocument",
            "action.aiDocument",
            "platform.editor.aiDocument",
        )
        .when("window.kind == 'project'")
        .in_group("Edit.Ai")
        .also_in(&["Editor.Popup.Ai"]),
        command("platform.aiFix", "action.aiFix", "platform.editor.aiFix")
            .when("window.kind == 'project'")
            .in_group("Edit.Ai")
            .also_in(&["Editor.Popup.Ai"]),
        command(
            "platform.aiTests",
            "action.aiTests",
            "platform.editor.aiTests",
        )
        .when("window.kind == 'project'")
        .in_group("Edit.Ai")
        .also_in(&["Editor.Popup.Ai"]),
        command(
            "platform.reformatCode",
            "action.reformatCode",
            "platform.editor.reformatCode",
        )
        .keys("CmdOrCtrl+Alt+L")
        .when("window.kind == 'project'")
        .in_group("Edit.Format")
        .also_in(&["Editor.Popup.Code"]),
        command(
            "platform.gotoLine",
            "action.gotoLine",
            "platform.editor.gotoLine",
        )
        .keys(if on_mac() { "CmdOrCtrl+L" } else { "Ctrl+G" })
        .when("window.kind == 'project'")
        .in_group("Navigate.Search"),
        command(
            "platform.fileStructure",
            "action.fileStructure",
            "platform.editor.fileStructure",
        )
        .keys("CmdOrCtrl+F12")
        .when("window.kind == 'project'")
        .in_group("Navigate.Search"),
        command(
            "platform.recentFiles",
            "action.recentFiles",
            "platform.visited.recentFiles",
        )
        .keys("CmdOrCtrl+E")
        .when("window.kind == 'project'")
        .in_group("Navigate.Visited"),
        command(
            "platform.toggleBookmark",
            "action.toggleBookmark",
            "platform.editor.toggleBookmark",
        )
        // macOS keeps F11 for itself.
        .keys(if on_mac() { "CmdOrCtrl+Alt+K" } else { "F11" })
        .when("window.kind == 'project'")
        .in_group("Navigate.Visited")
        .also_in(&["Editor.Popup.Navigate@after:platform.findUsages"]),
        command(
            "platform.bookmarks",
            "action.bookmarks",
            "platform.visited.bookmarks",
        )
        .keys(if on_mac() {
            "CmdOrCtrl+Alt+Shift+K"
        } else {
            "Shift+F11"
        })
        .when("window.kind == 'project'")
        .in_group("Navigate.Visited"),
        command(
            "platform.gotoDeclaration",
            "action.gotoDeclaration",
            "platform.editor.gotoDeclaration",
        )
        .keys("CmdOrCtrl+B")
        .when("window.kind == 'project'")
        .in_group("Navigate.Code")
        .also_in(&["Editor.Popup.Navigate"]),
        command(
            "platform.gotoImplementation",
            "action.gotoImplementation",
            "platform.editor.gotoImplementation",
        )
        .keys("CmdOrCtrl+Alt+B")
        .when("window.kind == 'project'")
        .in_group("Navigate.Code")
        .also_in(&["Editor.Popup.Navigate"]),
        command(
            "platform.gotoTypeDeclaration",
            "action.gotoTypeDeclaration",
            "platform.editor.gotoTypeDeclaration",
        )
        .keys("CmdOrCtrl+Shift+B")
        .when("window.kind == 'project'")
        .in_group("Navigate.Code"),
        command("platform.rename", "action.rename", "platform.editor.rename")
            .keys("Shift+F6")
            .when("window.kind == 'project'")
            .in_group("Refactor.Rename")
            .also_in(&["Editor.Popup.Refactor"]),
        command("platform.move", "action.move", "platform.editor.move")
            .keys("F6")
            .when("window.kind == 'project'")
            .in_group("Refactor.Rename")
            .also_in(&["Editor.Popup.Refactor"]),
        command("platform.inline", "action.inline", "platform.editor.inline")
            .keys("CmdOrCtrl+Alt+N")
            .when("window.kind == 'project'")
            .in_group("Refactor.Rename")
            .also_in(&["Editor.Popup.Refactor"]),
        command(
            "platform.changeSignature",
            "action.changeSignature",
            "platform.editor.changeSignature",
        )
        .keys("CmdOrCtrl+F6")
        .when("window.kind == 'project'")
        .in_group("Refactor.Rename")
        .also_in(&["Editor.Popup.Refactor"]),
        command(
            "platform.safeDelete",
            "action.safeDelete",
            "platform.editor.safeDelete",
        )
        .keys("Alt+Delete")
        .when("window.kind == 'project'")
        .in_group("Refactor.Rename")
        .also_in(&["Editor.Popup.Refactor"]),
        command("platform.pullUp", "action.pullUp", "platform.editor.pullUp")
            .when("window.kind == 'project'")
            .in_group("Refactor.Rename")
            .also_in(&["Editor.Popup.Refactor"]),
        command(
            "platform.pushDown",
            "action.pushDown",
            "platform.editor.pushDown",
        )
        .when("window.kind == 'project'")
        .in_group("Refactor.Rename")
        .also_in(&["Editor.Popup.Refactor"]),
        command(
            "platform.extractVariable",
            "action.extractVariable",
            "platform.editor.extractVariable",
        )
        .keys("CmdOrCtrl+Alt+V")
        .when("window.kind == 'project'")
        .in_group("Refactor.Extract")
        .also_in(&["Editor.Popup.Refactor.Extract"]),
        command(
            "platform.extractConstant",
            "action.extractConstant",
            "platform.editor.extractConstant",
        )
        .keys("CmdOrCtrl+Alt+C")
        .when("window.kind == 'project'")
        .in_group("Refactor.Extract")
        .also_in(&["Editor.Popup.Refactor.Extract"]),
        command(
            "platform.extractField",
            "action.extractField",
            "platform.editor.extractField",
        )
        .keys("CmdOrCtrl+Alt+F")
        .when("window.kind == 'project'")
        .in_group("Refactor.Extract")
        .also_in(&["Editor.Popup.Refactor.Extract"]),
        command(
            "platform.extractParameter",
            "action.extractParameter",
            "platform.editor.extractParameter",
        )
        .keys("CmdOrCtrl+Alt+P")
        .when("window.kind == 'project'")
        .in_group("Refactor.Extract")
        .also_in(&["Editor.Popup.Refactor.Extract"]),
        command(
            "platform.extractMethod",
            "action.extractMethod",
            "platform.editor.extractMethod",
        )
        .keys("CmdOrCtrl+Alt+M")
        .when("window.kind == 'project'")
        .in_group("Refactor.Extract")
        .also_in(&["Editor.Popup.Refactor.Extract"]),
        command(
            "platform.undoRefactoring",
            "action.undoRefactoring",
            "platform.editor.undoRefactoring",
        )
        .when("window.kind == 'project'")
        .in_group("Refactor.History"),
        command(
            "platform.findUsages",
            "action.findUsages",
            "platform.editor.findUsages",
        )
        .keys("Alt+F7")
        .when("window.kind == 'project'")
        .in_group("Navigate.Code")
        .also_in(&["Editor.Popup.Navigate"]),
        command(
            "platform.typeHierarchy",
            "action.typeHierarchy",
            "platform.editor.typeHierarchy",
        )
        .keys("Ctrl+H")
        .when("window.kind == 'project'")
        .in_group("Navigate.Code"),
        command(
            "platform.callHierarchy",
            "action.callHierarchy",
            "platform.editor.callHierarchy",
        )
        .keys("Ctrl+Alt+H")
        .when("window.kind == 'project'")
        .in_group("Navigate.Code"),
        command(
            "platform.quickDocumentation",
            "action.quickDocumentation",
            "platform.editor.quickDocumentation",
        )
        // F1 on macOS, where Cmd+Q quits; Ctrl+Q elsewhere.
        .keys(if on_mac() { "F1" } else { "Ctrl+Q" })
        .when("window.kind == 'project'")
        .in_group("Navigate.Code"),
        command(
            "platform.parameterInfo",
            "action.parameterInfo",
            "platform.editor.parameterInfo",
        )
        .keys("CmdOrCtrl+P")
        .when("window.kind == 'project'")
        .in_group("Navigate.Code"),
        command(
            "platform.closeTab",
            "action.closeTab",
            "platform.editor.closeTab",
        )
        .keys("CmdOrCtrl+W")
        .when("window.kind == 'project'")
        .in_group("File.Close@first")
        .also_in(&["EditorTab.Popup.Close@first"]),
        command(
            "platform.splitRight",
            "action.splitRight",
            "platform.editor.splitRight",
        )
        .when("window.kind == 'project'")
        .in_group("Window.Editor")
        .also_in(&["EditorTab.Popup.Split"]),
        command(
            "platform.splitDown",
            "action.splitDown",
            "platform.editor.splitDown",
        )
        .when("window.kind == 'project'")
        .in_group("Window.Editor")
        .also_in(&["EditorTab.Popup.Split"]),
        command(
            "platform.previewMarkdown",
            "action.previewMarkdown",
            "platform.editor.previewMarkdown",
        )
        .when("window.kind == 'project'")
        .in_group("Window.Preview"),
        command(
            "platform.previewEditor",
            "action.previewEditor",
            "platform.editor.previewEditor",
        )
        .when("window.kind == 'project'")
        .in_group("Window.Preview"),
        command(
            "platform.previewBeside",
            "action.previewBeside",
            "platform.editor.previewBeside",
        )
        .when("window.kind == 'project'")
        .in_group("Window.Preview"),
        command(
            "platform.previewBelow",
            "action.previewBelow",
            "platform.editor.previewBelow",
        )
        .when("window.kind == 'project'")
        .in_group("Window.Preview"),
        command(
            "platform.previewOnly",
            "action.previewOnly",
            "platform.editor.previewOnly",
        )
        .when("window.kind == 'project'")
        .in_group("Window.Preview"),
        command(
            "platform.previewDefault",
            "action.previewDefault",
            "platform.editor.previewDefault",
        )
        .when("window.kind == 'project'")
        .in_group("Window.Preview"),
        command(
            "platform.annotate",
            "action.annotate",
            "platform.editor.annotate",
        )
        .when("window.kind == 'project'")
        .in_group("Window.Editor")
        .also_in(&["Editor.Popup.Vcs"]),
        // The lines changed since the file's base (see change_trackers.rs).
        command(
            "platform.rollbackChanges",
            "action.rollbackChanges",
            "platform.editor.rollbackChanges",
        )
        .keys("CmdOrCtrl+Alt+Z")
        .when("window.kind == 'project'")
        .in_group("Editor.Popup.Vcs"),
        command(
            "platform.nextChange",
            "action.nextChange",
            "platform.editor.nextChange",
        )
        .keys("CmdOrCtrl+Alt+Shift+Down")
        .when("window.kind == 'project'")
        .in_group("Navigate.Changes"),
        command(
            "platform.previousChange",
            "action.previousChange",
            "platform.editor.previousChange",
        )
        .keys("CmdOrCtrl+Alt+Shift+Up")
        .when("window.kind == 'project'")
        .in_group("Navigate.Changes"),
        command("platform.closeProject", "action.closeProject", CLOSE_WINDOW)
            .when("window.kind == 'project'")
            .in_group("File.Close"),
        command("platform.quit", "action.quit", QUIT)
            .when("os != 'macos'")
            .in_group("File.Exit"),
        command("platform.run", "action.run", "platform.run.run")
            .keys("Shift+F10")
            .when("window.kind == 'project'")
            .in_group("Run.Run"),
        command("platform.debug", "action.debug", "platform.run.debug")
            .keys("Shift+F9")
            .when("window.kind == 'project'")
            .in_group("Run.Run"),
        // What is at the cursor of the editor: its main class, its test.
        command("platform.runFile", "action.runFile", "platform.run.runFile")
            .keys("Ctrl+Shift+F10")
            .when("window.kind == 'project'")
            .in_group("Run.Run")
            .also_in(&["Editor.Popup.Run"]),
        command(
            "platform.debugFile",
            "action.debugFile",
            "platform.run.debugFile",
        )
        .keys("Ctrl+Shift+F9")
        .when("window.kind == 'project'")
        .in_group("Run.Run")
        .also_in(&["Editor.Popup.Run"]),
        command("platform.stop", "action.stop", "platform.run.stop")
            .keys("CmdOrCtrl+F2")
            .when("window.kind == 'project'")
            .in_group("Run.Run"),
        // The whole project, by its build systems.
        command(
            "platform.buildProject",
            "action.buildProject",
            "platform.build.build",
        )
        .keys("CmdOrCtrl+F9")
        .when("window.kind == 'project'")
        .in_group("Run.Build"),
        // The module of the active editor's file.
        command(
            "platform.buildModule",
            "action.buildModule",
            "platform.build.module",
        )
        .when("window.kind == 'project'")
        .in_group("Run.Build"),
        command(
            "platform.rebuildProject",
            "action.rebuildProject",
            "platform.build.rebuild",
        )
        .when("window.kind == 'project'")
        .in_group("Run.Build"),
        command(
            "platform.cleanProject",
            "action.cleanProject",
            "platform.build.clean",
        )
        .when("window.kind == 'project'")
        .in_group("Run.Build"),
        // Its code, by the code quality tools plugins bring.
        command("platform.inspectCode", "action.inspectCode", INSPECT_CODE)
            .when("window.kind == 'project'")
            .in_group("Run.Build"),
        command(
            "platform.checkProject",
            "action.checkProject",
            "platform.build.check",
        )
        .when("window.kind == 'project'")
        .in_group("Run.Build"),
        command("platform.resume", "action.resume", "platform.debug.resume")
            .keys("F9")
            .when("window.kind == 'project'")
            .in_group("Run.Debug"),
        // One key for both, as some key schemes have it; in no menu, which have each of them.
        command(
            "platform.startOrResume",
            "action.startOrResume",
            "platform.debug.startOrResume",
        )
        .when("window.kind == 'project'"),
        command("platform.pause", "action.pause", "platform.debug.pause")
            .when("window.kind == 'project'")
            .in_group("Run.Debug"),
        command(
            "platform.stepOver",
            "action.stepOver",
            "platform.debug.stepOver",
        )
        .keys("F8")
        .when("window.kind == 'project'")
        .in_group("Run.Debug"),
        command(
            "platform.stepInto",
            "action.stepInto",
            "platform.debug.stepInto",
        )
        .keys("F7")
        .when("window.kind == 'project'")
        .in_group("Run.Debug"),
        command(
            "platform.stepOut",
            "action.stepOut",
            "platform.debug.stepOut",
        )
        .keys("Shift+F8")
        .when("window.kind == 'project'")
        .in_group("Run.Debug"),
        command(
            "platform.reloadClasses",
            "action.reloadClasses",
            "platform.debug.reload",
        )
        .when("window.kind == 'project'")
        .in_group("Run.Debug"),
        command(
            "platform.toggleBreakpoint",
            "action.toggleBreakpoint",
            "platform.debug.toggleBreakpoint",
        )
        .keys("CmdOrCtrl+F8")
        .when("window.kind == 'project'")
        .in_group("Run.Breakpoints"),
        command(
            "platform.editRunConfigurations",
            "action.editRunConfigurations",
            "platform.run.edit",
        )
        .when("window.kind == 'project'")
        .in_group("Run.Configurations"),
        command(
            "platform.pasteOutput",
            "action.pasteOutput",
            "platform.run.paste",
        )
        .when("window.kind == 'project'")
        .in_group("Run.Configurations"),
        role("platform.undo", "action.undo", "undo").in_group("Edit.History"),
        role("platform.redo", "action.redo", "redo").in_group("Edit.History"),
        role("platform.cut", "action.cut", "cut")
            .in_group("Edit.Clipboard")
            .also_in(&["Editor.Popup.Clipboard"]),
        role("platform.copy", "action.copy", "copy")
            .in_group("Edit.Clipboard")
            .also_in(&["Editor.Popup.Clipboard"]),
        command(
            "platform.codePicture",
            "action.codePicture",
            "platform.editor.codePicture",
        )
        .when("window.kind == 'project'")
        .in_group("Edit.Clipboard@after:platform.copy")
        .also_in(&["Editor.Popup.Clipboard@after:platform.copy"]),
        role("platform.paste", "action.paste", "paste")
            .in_group("Edit.Clipboard")
            .also_in(&["Editor.Popup.Clipboard"]),
        command(
            "platform.pasteFromHistory",
            "action.pasteFromHistory",
            CLIPBOARD_HISTORY,
        )
        .keys("CmdOrCtrl+Shift+V")
        .when("window.kind == 'project'")
        .in_group("Edit.Clipboard"),
        command(
            "platform.closeOtherTabs",
            "action.closeOtherTabs",
            "platform.editor.closeOtherTabs",
        )
        .when("window.kind == 'project'")
        .in_group("EditorTab.Popup.Close"),
        command(
            "platform.closeTabsToRight",
            "action.closeTabsToRight",
            "platform.editor.closeTabsToRight",
        )
        .when("window.kind == 'project'")
        .in_group("EditorTab.Popup.Close"),
        command(
            "platform.closeAllTabs",
            "action.closeAllTabs",
            "platform.editor.closeAllTabs",
        )
        .when("window.kind == 'project'")
        .in_group("EditorTab.Popup.Close"),
        command(
            "platform.reopenClosedTab",
            "action.reopenClosedTab",
            "platform.editor.reopenClosedTab",
        )
        .keys("CmdOrCtrl+Shift+T")
        .when("window.kind == 'project'")
        .in_group("File.Close@first")
        .also_in(&["EditorTab.Popup.Close"]),
        command(
            "platform.newFile",
            "action.newFile",
            "platform.files.newFile",
        )
        .when("window.kind == 'project' && item.path")
        .icon("file")
        .in_group("ProjectView.Popup.New@first"),
        command(
            "platform.newFolder",
            "action.newFolder",
            "platform.files.newFolder",
        )
        .when("window.kind == 'project' && item.path")
        .icon("folder")
        .in_group("ProjectView.Popup.New@after:platform.newFile"),
        command(
            "platform.editFileTemplates",
            "action.editFileTemplates",
            "platform.files.editTemplates",
        )
        .when("window.kind == 'project' && item.path")
        .in_group("ProjectView.Popup.New.Own@last"),
        command("platform.cutFile", "action.cut", "platform.files.cut")
            .when("window.kind == 'project' && item.path && !item.pinned")
            .in_group("ProjectView.Popup.Edit"),
        command("platform.copyFile", "action.copy", "platform.files.copy")
            .when("window.kind == 'project' && item.path")
            .in_group("ProjectView.Popup.Edit"),
        command("platform.pasteFile", "action.paste", "platform.files.paste")
            .when("window.kind == 'project' && item.path && !item.several")
            .in_group("ProjectView.Popup.Edit"),
        command(
            "platform.renameFile",
            "action.renameFile",
            "platform.files.rename",
        )
        .when("window.kind == 'project' && item.path && !item.several && !item.pinned")
        .in_group("ProjectView.Popup.Edit"),
        command(
            "platform.deleteFile",
            "action.deleteFile",
            "platform.files.delete",
        )
        .when("window.kind == 'project' && item.path && !item.pinned")
        .in_group("ProjectView.Popup.Edit"),
        // Through the file's language when it can (a Java class to another package).
        command("platform.moveFile", "action.move", "platform.files.move")
            .when("window.kind == 'project' && item.path && !item.several && !item.pinned")
            .in_group("ProjectView.Popup.Refactor"),
        command(
            "platform.revealFile",
            if on_mac() {
                "action.revealInFinder"
            } else if client_os() == "windows" {
                "action.revealInExplorer"
            } else {
                "action.revealInFileManager"
            },
            "platform.files.reveal",
        )
        .when("window.kind == 'project' && item.path")
        .in_group("ProjectView.Popup.Path"),
        // The file of the active editor, or of the tab a context menu was opened on, in the
        // tree that shows the project's files.
        command(
            "platform.selectInProject",
            "action.selectInProject",
            "platform.editor.selectInProject",
        )
        .keys("Alt+F1")
        .when("window.kind == 'project'")
        .in_group("Navigate.Search@after:platform.fileStructure")
        .also_in(&["EditorTab.Popup.Path@first"]),
        // The path of the tab, or of the item, a context menu was opened on.
        command(
            "platform.copyPath",
            "action.copyPath",
            "platform.editor.copyPath",
        )
        .keys("CmdOrCtrl+Shift+C")
        .when("window.kind == 'project'")
        .in_group("EditorTab.Popup.Path")
        .also_in(&["ProjectView.Popup.Path", "ProjectView.Library.Path"]),
        command(
            "platform.macroRecord",
            "action.macroRecord",
            "platform.editor.macroRecord",
        )
        .keys("CmdOrCtrl+Alt+Shift+R")
        .when("window.kind == 'project'")
        .in_group("Edit.Macros"),
        command(
            "platform.macroPlay",
            "action.macroPlay",
            "platform.editor.macroPlay",
        )
        .keys("CmdOrCtrl+Alt+Shift+P")
        .when("window.kind == 'project'")
        .in_group("Edit.Macros"),
        command("platform.macros", "action.macros", "platform.editor.macros")
            .when("window.kind == 'project'")
            .in_group("Edit.Macros"),
        command(
            "platform.focusMode",
            "action.focusMode",
            "platform.editor.focusMode",
        )
        .keys("CmdOrCtrl+Alt+Shift+F")
        .when("window.kind == 'project'")
        .in_group("Window.View"),
        role("platform.selectAll", "action.selectAll", "selectAll").in_group("Edit.Select"),
        command("platform.zoomIn", "action.zoomIn", ZOOM_IN)
            .keys("CmdOrCtrl+=")
            .in_group("Window.Zoom"),
        command("platform.zoomOut", "action.zoomOut", ZOOM_OUT)
            .keys("CmdOrCtrl+-")
            .in_group("Window.Zoom"),
        command("platform.zoomReset", "action.zoomReset", ZOOM_RESET)
            .keys("CmdOrCtrl+0")
            .in_group("Window.Zoom"),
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
            icon: entry
                .icon
                .or_else(|| icon_of(entry.id))
                .map(ToString::to_string),
            placements: std::iter::once(entry.group)
                .chain(entry.also.iter().copied())
                .filter(|group| !group.is_empty())
                .map(Placement::parse)
                .collect::<Result<_>>()?,
        });
    }
    Ok(())
}

#[cfg(test)]
#[path = "menus_test.rs"]
mod tests;
