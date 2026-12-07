//! Installed plugins in the desktop core.
//!
//! At start the shell reads the plugins it ships and the ones the user installed (a user's copy
//! of a plugin wins over the shipped one), registers them with their enabled state, and lets
//! the registry resolve them against each other and the platform. Every plugin that resolves
//! contributes what its manifest declares, without running any of its code: its messages (or,
//! for a language pack, its translations), actions and action groups for the menus, tool
//! windows and status bar widgets. Running plugin code comes with the plugin runtimes; until
//! then a plugin's actions show but stay disabled, because nothing implements their commands.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use devforge_base::{Error, PluginId, Result};
use devforge_core::{ActionDef, GroupDef, MenuRegistry, Placement, WhenExpr};
use devforge_ext::MessageBus;
use devforge_i18n::{Messages, SOURCE_LOCALE, parse_messages};
use devforge_plugin_manager::{
    DisabledList, InstallReason, InstalledPlugin, Origin, PluginDirs, PluginRecord, PluginRegistry,
    PluginState, check_path, read_language_pack, scan_installed,
};
use devforge_plugin_manifest::{ActionDecl, Manifest};
use devforge_plugin_resolver::Environment;
use devforge_protocol::Router;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::grammars::{GrammarDef, Grammars};
use crate::i18n::Translations;
use crate::plugin_files::PluginFiles;
use crate::sessions::to_value;
use crate::settings::SettingsService;
use crate::views::{ViewNode, Views, read_view};
use crate::workbench::{Alignment, Anchor, StatusBarWidget, ToolWindow, Workbench};

/// Extension points of the platform that take declarative contributions.
pub const ACTION_GROUP_POINT: &str = "org.devlive.devforge.platform.actionGroup";
pub const TOOL_WINDOW_POINT: &str = "org.devlive.devforge.platform.toolWindow";
pub const STATUS_BAR_WIDGET_POINT: &str = "org.devlive.devforge.platform.statusBarWidget";
pub const TEXTMATE_GRAMMAR_POINT: &str = "org.devlive.devforge.platform.textmateGrammar";

/// Where a plugin's own messages live, one file per locale.
const LOCALES_DIR: &str = "locales";

/// The services plugins contribute to.
#[derive(Debug, Clone)]
pub struct Targets {
    pub translations: Arc<Translations>,
    pub menus: Arc<MenuRegistry>,
    pub workbench: Arc<Workbench>,
    pub grammars: Arc<Grammars>,
    pub views: Arc<Views>,
    pub files: Arc<PluginFiles>,
    pub settings: Arc<SettingsService>,
}

/// One plugin as `plugins/list` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSummary {
    pub id: PluginId,
    /// Translation key in the plugin's messages.
    pub name: String,
    pub version: String,
    pub state: PluginState,
    pub origin: Origin,
    /// Why it does not contribute, if it does not.
    pub problem: Option<String>,
}

#[derive(Debug)]
pub struct Plugins {
    registry: Arc<PluginRegistry>,
    targets: Targets,
}

/// The platform and the API packages plugins are checked against.
pub fn environment() -> Environment {
    let platform = Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version::new(0, 0, 0));
    Environment {
        platform,
        api: [("devforge:platform".to_string(), Version::new(1, 0, 0))]
            .into_iter()
            .collect(),
    }
}

impl Plugins {
    pub fn new(targets: Targets) -> Self {
        Self {
            registry: Arc::new(PluginRegistry::new(
                MessageBus::new("plugins"),
                environment(),
            )),
            targets,
        }
    }

    pub fn registry(&self) -> &Arc<PluginRegistry> {
        &self.registry
    }

    /// Registers the plugins under each root (earlier roots win over later ones for the same
    /// plugin), resolves them and applies the contributions of those that resolve. Returns what
    /// could not be loaded; nothing here stops the others.
    pub fn load(&self, roots: &[(PluginDirs, Origin)], disabled: &DisabledList) -> Vec<Error> {
        let mut problems = Vec::new();
        for (dirs, origin) in roots {
            let installed = match scan_installed(dirs) {
                Ok(installed) => installed,
                Err(error) => {
                    problems.push(error);
                    continue;
                }
            };
            problems.extend(installed.problems);
            for plugin in installed.plugins {
                if self.registry.get(plugin.manifest.id()).is_some() {
                    continue;
                }
                let id = plugin.manifest.id().clone();
                let off = disabled.is_disabled(&id) || disabled.is_quarantined(&id);
                if let Err(error) = self.registry.register(
                    plugin.manifest,
                    plugin.location,
                    *origin,
                    BTreeSet::from([InstallReason::Explicit]),
                    off,
                ) {
                    problems.push(error);
                }
            }
        }
        self.registry.resolve_all();
        for record in self.registry.contributing() {
            if let Err(error) = self.contribute(&record) {
                problems.push(error);
            }
        }
        problems
    }

    /// Applies what `record` declares.
    pub fn contribute(&self, record: &PluginRecord) -> Result<()> {
        let manifest = &record.manifest;
        let id = manifest.id().clone();
        if manifest.is_language_pack() {
            let installed = InstalledPlugin {
                manifest: Manifest::clone(manifest),
                location: record.location.clone(),
            };
            self.targets
                .translations
                .add_pack(read_language_pack(&installed)?);
            return Ok(());
        }
        self.targets.files.add(id.clone(), record.location.clone());
        let (source, locales) = read_locales(&id, &record.location)?;
        self.targets.translations.add_plugin(
            id.clone(),
            manifest.plugin.version.clone(),
            source,
            locales,
        );
        if let Some(decl) = &manifest.settings {
            let (page, title, parent, section) =
                settings_page(&id, &manifest.plugin.name, decl.page.as_ref())?;
            check_path(&decl.schema)
                .map_err(|e| invalid(&id, "settings", decl.schema.clone()).caused_by(e))?;
            let text = fs::read_to_string(record.location.join(&decl.schema))
                .map_err(|e| invalid(&id, "settings", e.to_string()))?;
            let schema: Value =
                serde_json::from_str(&text).map_err(|e| invalid(&id, "settings", e.to_string()))?;
            self.targets.settings.add_page(
                &id,
                &page,
                &title,
                parent.as_deref(),
                &section,
                &schema,
            )?;
        }
        for action in &manifest.actions {
            self.targets.menus.add_action(action_def(&id, action)?);
        }
        for payload in extensions(manifest, ACTION_GROUP_POINT) {
            self.targets.menus.add_group(group_def(&id, payload)?);
        }
        for payload in extensions(manifest, TOOL_WINDOW_POINT) {
            let (window, view) = tool_window(manifest, &record.location, payload)?;
            if let Some(view) = view {
                let actions = manifest
                    .actions
                    .iter()
                    .map(|action| (action.id.clone(), action.text.clone()))
                    .collect();
                self.targets
                    .views
                    .add(&window.id, id.clone(), view, actions);
            }
            self.targets.workbench.add_tool_window(window);
        }
        for payload in extensions(manifest, TEXTMATE_GRAMMAR_POINT) {
            self.targets
                .grammars
                .add(grammar_def(&id, &record.location, payload)?);
        }
        for payload in extensions(manifest, STATUS_BAR_WIDGET_POINT) {
            self.targets
                .workbench
                .add_status_bar_widget(status_bar_widget(&id, payload)?);
        }
        Ok(())
    }

    /// Takes back everything `plugin` contributed.
    pub fn withdraw(&self, plugin: &PluginId) {
        self.targets.translations.remove_plugin(plugin);
        self.targets.menus.remove_plugin(plugin);
        self.targets.workbench.remove_plugin(plugin);
        self.targets.grammars.remove_plugin(plugin);
        self.targets.views.remove_plugin(plugin);
        self.targets.files.remove_plugin(plugin);
        self.targets.settings.remove_plugin(plugin);
    }

    /// Every registered plugin, ordered by id.
    pub fn list(&self) -> Vec<PluginSummary> {
        self.registry
            .list()
            .into_iter()
            .map(|record| PluginSummary {
                id: record.id().clone(),
                name: record.manifest.plugin.name.clone(),
                version: record.manifest.plugin.version.to_string(),
                state: record.state,
                origin: record.origin,
                problem: record.problem.as_ref().map(|p| p.code().to_string()),
            })
            .collect()
    }

    /// Adds the `plugins/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("plugins/list", move |_params, _context| {
            to_value(&this.list())
        })?;
        Ok(())
    }
}

fn extensions<'a>(manifest: &'a Manifest, point: &str) -> impl Iterator<Item = &'a Value> {
    manifest.extensions.get(point).into_iter().flatten()
}

fn invalid(plugin: &PluginId, what: &str, reason: impl Into<String>) -> Error {
    Error::new("plugin.contribution.invalid")
        .with("plugin", plugin.as_str())
        .with("contribution", what)
        .with("reason", reason.into())
}

/// The plugin's `locales/en.json` (required when the folder exists, empty otherwise) and its
/// other `locales/<locale>.json` files.
fn read_locales(plugin: &PluginId, location: &Path) -> Result<(Messages, Vec<(String, Messages)>)> {
    let dir = location.join(LOCALES_DIR);
    let Ok(listing) = fs::read_dir(&dir) else {
        return Ok((Messages::new(), Vec::new()));
    };
    let mut source = Messages::new();
    let mut others = Vec::new();
    for entry in listing.flatten() {
        let path = entry.path();
        let Some(locale) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".json"))
        else {
            continue;
        };
        let text =
            fs::read_to_string(&path).map_err(|e| invalid(plugin, "locales", e.to_string()))?;
        let messages = parse_messages(&text)
            .map_err(|e| invalid(plugin, "locales", format!("{locale}.json")).caused_by(e))?;
        if locale == SOURCE_LOCALE {
            source = messages;
        } else {
            others.push((locale.to_string(), messages));
        }
    }
    Ok((source, others))
}

fn placements(plugin: &PluginId, groups: &[String]) -> Result<Vec<Placement>> {
    groups
        .iter()
        .map(|group| {
            Placement::parse(group)
                .map_err(|e| invalid(plugin, "placement", group.clone()).caused_by(e))
        })
        .collect()
}

fn when(plugin: &PluginId, source: Option<&str>) -> Result<Option<WhenExpr>> {
    source
        .map(|text| WhenExpr::parse(text).map_err(|e| invalid(plugin, "when", text).caused_by(e)))
        .transpose()
}

/// An `[[actions]]` entry as a menu action.
pub fn action_def(plugin: &PluginId, action: &ActionDecl) -> Result<ActionDef> {
    Ok(ActionDef {
        id: action.id.clone(),
        plugin: plugin.clone(),
        command: action.command.clone(),
        text: action.text.clone(),
        role: None,
        when: when(plugin, action.when.as_deref())?,
        keybinding: action.keybinding.clone(),
        placements: placements(plugin, &action.groups)?,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GroupPayload {
    id: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    popup: bool,
    #[serde(default)]
    when: Option<String>,
    #[serde(default)]
    groups: Vec<String>,
}

/// An `actionGroup` extension as a menu group.
pub fn group_def(plugin: &PluginId, payload: &Value) -> Result<GroupDef> {
    let group: GroupPayload = serde_json::from_value(payload.clone())
        .map_err(|e| invalid(plugin, ACTION_GROUP_POINT, e.to_string()))?;
    if group.popup && group.text.is_none() {
        return Err(invalid(
            plugin,
            ACTION_GROUP_POINT,
            "a popup group needs a text",
        ));
    }
    Ok(GroupDef {
        id: group.id,
        plugin: plugin.clone(),
        text: group.text,
        popup: group.popup,
        when: when(plugin, group.when.as_deref())?,
        placements: placements(plugin, &group.groups)?,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolWindowPayload {
    id: String,
    title: String,
    #[serde(default)]
    anchor: Option<Anchor>,
    #[serde(default)]
    icon: Option<String>,
    /// A declarative view file in the plugin's package.
    #[serde(default)]
    view: Option<String>,
    /// A UI module under the plugin's `ui/` folder; needs the `ui-module` permission.
    #[serde(default)]
    module: Option<String>,
    /// An HTML page under the plugin's `ui/` folder shown in a sandboxed frame; needs the
    /// `webview` permission.
    #[serde(default)]
    webview: Option<String>,
}

/// The permission a plugin needs to put its own components in the page.
pub const UI_MODULE_PERMISSION: &str = "ui-module";
/// The permission a plugin needs to show its own pages in a sandboxed frame.
pub const WEBVIEW_PERMISSION: &str = "webview";

/// A `toolWindow` extension and the view it shows, read from `location` (the plugin's
/// directory). The id is qualified with the plugin's; an icon given as a file path waits for
/// plugin resources and is dropped for now.
pub fn tool_window(
    manifest: &Manifest,
    location: &Path,
    payload: &Value,
) -> Result<(ToolWindow, Option<ViewNode>)> {
    let plugin = manifest.id();
    let window: ToolWindowPayload = serde_json::from_value(payload.clone())
        .map_err(|e| invalid(plugin, TOOL_WINDOW_POINT, e.to_string()))?;
    let contents = [&window.view, &window.module, &window.webview]
        .iter()
        .filter(|c| c.is_some())
        .count();
    if contents > 1 {
        return Err(invalid(
            plugin,
            TOOL_WINDOW_POINT,
            "one of view, module and webview",
        ));
    }
    for (file, permission, refusal) in [
        (
            &window.module,
            UI_MODULE_PERMISSION,
            "plugin.ui-module.not-permitted",
        ),
        (
            &window.webview,
            WEBVIEW_PERMISSION,
            "plugin.webview.not-permitted",
        ),
    ] {
        let Some(file) = file else { continue };
        check_path(file)
            .map_err(|e| invalid(plugin, TOOL_WINDOW_POINT, file.clone()).caused_by(e))?;
        if !file.starts_with("ui/") {
            return Err(invalid(
                plugin,
                TOOL_WINDOW_POINT,
                "panel files live under ui/",
            ));
        }
        if !manifest.permissions.ui.iter().any(|p| p == permission) {
            return Err(Error::new(refusal)
                .with("plugin", plugin.as_str())
                .with("file", file.as_str()));
        }
    }
    let view = match &window.view {
        Some(file) => {
            check_path(file)
                .map_err(|e| invalid(plugin, TOOL_WINDOW_POINT, file.clone()).caused_by(e))?;
            Some(read_view(&location.join(file))?)
        }
        None => None,
    };
    let tool_window = ToolWindow {
        id: format!("{plugin}.{}", window.id),
        plugin: plugin.clone(),
        title: window.title,
        icon: window.icon.filter(|icon| !icon.contains(['/', '.'])),
        anchor: window.anchor.unwrap_or(Anchor::Left),
        has_view: view.is_some(),
        module: window.module,
        webview: window.webview,
        version: manifest.plugin.version.to_string(),
    };
    Ok((tool_window, view))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WidgetPayload {
    id: String,
    text: String,
    #[serde(default)]
    tooltip: Option<String>,
    #[serde(default)]
    alignment: Option<Alignment>,
    #[serde(default)]
    order: i32,
}

/// A `statusBarWidget` extension; the id is qualified with the plugin's.
pub fn status_bar_widget(plugin: &PluginId, payload: &Value) -> Result<StatusBarWidget> {
    let widget: WidgetPayload = serde_json::from_value(payload.clone())
        .map_err(|e| invalid(plugin, STATUS_BAR_WIDGET_POINT, e.to_string()))?;
    Ok(StatusBarWidget {
        id: format!("{plugin}.{}", widget.id),
        plugin: plugin.clone(),
        alignment: widget.alignment.unwrap_or(Alignment::Right),
        text: widget.text,
        tooltip: widget.tooltip,
        order: widget.order,
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SettingsPagePayload {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    section: Option<String>,
}

/// Where a plugin's settings go: `(page id, title key, parent page, section)`. Without a page
/// table the page and section are named after the plugin (`maven` for `…devforge.maven`) and
/// the page is titled with the plugin's name.
fn settings_page(
    plugin: &PluginId,
    name: &str,
    page: Option<&Value>,
) -> Result<(String, String, Option<String>, String)> {
    let payload: SettingsPagePayload = match page {
        Some(page) => serde_json::from_value(page.clone())
            .map_err(|e| invalid(plugin, "settings", e.to_string()))?,
        None => SettingsPagePayload::default(),
    };
    let short = plugin
        .as_str()
        .rsplit('.')
        .next()
        .unwrap_or(plugin.as_str())
        .to_string();
    Ok((
        payload.id.unwrap_or_else(|| short.clone()),
        payload.title.unwrap_or_else(|| name.to_string()),
        payload.parent,
        payload.section.unwrap_or(short),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GrammarPayload {
    language: String,
    scope_name: String,
    grammar: String,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    filenames: Vec<String>,
}

/// A `textmateGrammar` extension; the grammar file lives in the plugin's directory.
pub fn grammar_def(plugin: &PluginId, location: &Path, payload: &Value) -> Result<GrammarDef> {
    let grammar: GrammarPayload = serde_json::from_value(payload.clone())
        .map_err(|e| invalid(plugin, TEXTMATE_GRAMMAR_POINT, e.to_string()))?;
    check_path(&grammar.grammar).map_err(|e| {
        invalid(plugin, TEXTMATE_GRAMMAR_POINT, grammar.grammar.clone()).caused_by(e)
    })?;
    Ok(GrammarDef {
        plugin: plugin.clone(),
        language: grammar.language,
        scope_name: grammar.scope_name,
        file: location.join(&grammar.grammar),
        extensions: grammar.extensions,
        filenames: grammar.filenames,
    })
}

#[cfg(test)]
#[path = "plugins_test.rs"]
mod tests;
