//! Settings and their pages.
//!
//! The platform and plugins declare their settings as JSON Schema objects, one section each
//! (`editor.fontSize` is the `fontSize` property of the `editor` section), and say where the
//! page goes in the settings dialog. The page draws itself from the schema: `title` and
//! `description` are translation keys of the declaring plugin; `x-order` orders properties
//! (by key otherwise); `x-enumTitles` names the values of an `enum`.
//!
//! What the user sets lives in `settings.json` in the configuration directory, written whole
//! on every change. Values a policy fixes are shown locked.
//!
//! A plugin's code reads and writes the settings it declared (and no others) with
//! `settings/get` (`{keys?}` → `{key: value}`, all of its settings without `keys`) and
//! `settings/set` (`{key, value}`, `null` for the default), and hears of their changes, wherever
//! they come from, as the event [`PLUGIN_CHANGED_EVENT`] (`{keys}`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use devforge_base::{Error, PluginId, Result};
use devforge_ext::{MessageBus, Scope};
use devforge_protocol::{Endpoint, Router};
use devforge_settings::{Layer, SETTINGS_CHANGED, Settings, SettingsChanged};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::sessions::{Listeners, from_value, lock, to_value};

/// Sent to every session when settings change: `{ "keys": [...] }`.
pub const CHANGED: &str = "settings/changed";
/// The event a plugin gets (`{keys}`) when settings it declared change.
pub const PLUGIN_CHANGED_EVENT: &str = "platform.settings.changed";

/// Platform settings every window reads.
#[cfg_attr(not(feature = "shell"), allow(dead_code))]
pub const THEME: &str = "appearance.theme";
/// The interface language: `system`, or a locale an installed language pack provides.
pub const LANGUAGE: &str = "appearance.language";
/// The key scheme: `default`, or one a plugin contributes (see `key_schemes.rs`).
pub const KEYMAP: &str = "appearance.keymap";
/// The size of the whole interface in percent (see `zoom.rs`).
pub const ZOOM: &str = "appearance.zoom";
/// Whether quitting asks first (unsaved changes are always asked about).
pub const CONFIRM_QUIT: &str = "system.confirmQuit";
/// Whether unsaved changes are kept when quitting or closing a window (see `hot_exit.rs`).
pub const HOT_EXIT: &str = "system.hotExit";
/// Whether what runs is built from the project's sources first (see `executions.rs`).
pub const BUILD_BEFORE_RUN: &str = "system.buildBeforeRun";
/// Whether the projects open at quit open again at start.
#[cfg_attr(not(feature = "shell"), allow(dead_code))]
pub const REOPEN_PROJECTS: &str = "system.reopenProjects";
/// The network section: proxy, certificates and mirrors for downloads (see `downloads.rs`).
pub const NETWORK: &str = "network";
/// Whether third-party programs may be downloaded: `ask`, `always` or `never`.
pub const DOWNLOADS: &str = "network.downloads";

/// A page of the settings dialog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageInfo {
    pub id: String,
    pub plugin: PluginId,
    /// Translation key in the plugin's messages.
    pub title: String,
    /// The page it sits under, if any.
    pub parent: Option<String>,
    /// The group of the parent's settings these are shown in, instead of on a page of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// What the settings are divided into, those of plugins too; none when they are one list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<PageGroup>,
    /// A page the plugin draws itself: its UI module (under `ui/`) and the plugin's version,
    /// instead of settings from a schema.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<PageModule>,
    /// Whether SDKs are chosen there; it is given the kind as `part`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sdks: bool,
}

/// A part of a page: settings name it with `x-group`, plugins with `group` beside `parent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageGroup {
    pub id: String,
    /// Translation key in the messages of the page's plugin.
    pub title: String,
}

/// The UI module a plugin draws one of its settings pages with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageModule {
    pub path: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq)]
struct Page {
    info: PageInfo,
    section: String,
    schema: Value,
}

/// One setting on a page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Property {
    pub key: String,
    pub schema: Value,
    pub value: Value,
    /// Where the value comes from: `default`, `user`, `project` or `policy`.
    pub source: Layer,
    pub locked: bool,
    /// Whether the user's stored value is ignored because it does not fit the schema.
    pub invalid: bool,
}

/// What `settings/page` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageContent {
    #[serde(flatten)]
    pub info: PageInfo,
    pub properties: Vec<Property>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageParams {
    id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetParams {
    key: String,
    /// `null` returns the setting to its default.
    value: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GetParams {
    keys: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PluginGetParams {
    #[serde(default)]
    keys: Option<Vec<String>>,
}

type KeyObserver = Box<dyn Fn(&[String]) + Send + Sync>;

/// Those told which keys changed.
#[derive(Default)]
struct KeyObservers(Mutex<Vec<KeyObserver>>);

impl std::fmt::Debug for KeyObservers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("KeyObservers")
            .field(&lock(&self.0).len())
            .finish()
    }
}

#[derive(Debug)]
pub struct SettingsService {
    settings: Arc<Settings>,
    pages: RwLock<Vec<Page>>,
    /// Where the user's values are saved; `None` keeps them in memory.
    file: Option<PathBuf>,
    /// One save at a time, so files are never interleaved.
    saving: Mutex<()>,
    listeners: Arc<Listeners>,
    key_observers: Arc<KeyObservers>,
    /// Owns the change subscription; each plugin's declarations live in a child scope.
    scope: Arc<Scope>,
    plugin_scopes: Mutex<BTreeMap<PluginId, Arc<Scope>>>,
}

/// The platform's own pages.
fn platform_pages() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        (
            "appearance",
            "settings.pages.appearance",
            json!({
                "type": "object",
                "properties": {
                    // `system`, `light`, `dark` or a contributed theme (see themes.rs); the
                    // page offers the themes there are.
                    "theme": {
                        "type": "string",
                        "minLength": 1,
                        "default": "system",
                        "title": "settings.appearance.theme",
                        "description": "settings.appearance.themeHint",
                        "x-control": "theme",
                        "x-order": 1
                    },
                    // `auto`, `none` or a contributed set (see icon_themes.rs).
                    "icons": {
                        "type": "string",
                        "minLength": 1,
                        "default": "auto",
                        "title": "settings.appearance.icons",
                        "description": "settings.appearance.iconsHint",
                        "x-control": "iconTheme",
                        "x-order": 2
                    },
                    // `system` or a locale; the page offers the languages packs provide.
                    "language": {
                        "type": "string",
                        "minLength": 1,
                        "default": "system",
                        "title": "settings.appearance.language",
                        "description": "settings.appearance.languageHint",
                        "x-control": "language",
                        "x-order": 2
                    },
                    "zoom": {
                        "type": "integer", "minimum": 50, "maximum": 200, "default": 100,
                        "title": "settings.appearance.zoom",
                        "description": "settings.appearance.zoomHint",
                        "x-order": 3
                    },
                    "keymap": {
                        "type": "string",
                        "minLength": 1,
                        "default": "default",
                        "title": "settings.appearance.keymap",
                        "description": "settings.appearance.keymapHint",
                        "x-control": "keymap",
                        "x-order": 4
                    },
                    // The user's choices by window id; the others are as their plugins say.
                    "toolWindowButtons": {
                        "type": "object",
                        "additionalProperties": { "type": "boolean" },
                        "default": {},
                        "title": "settings.appearance.toolWindowButtons",
                        "description": "settings.appearance.toolWindowButtonsHint",
                        "x-control": "toolWindowButtons",
                        "x-order": 5
                    }
                }
            }),
        ),
        (
            "editor",
            "settings.pages.editor",
            json!({
                "type": "object",
                "properties": {
                    "fontSize": {
                        "type": "integer", "minimum": 8, "maximum": 40, "default": 13,
                        "title": "settings.editor.fontSize", "x-order": 1
                    },
                    "tabSize": {
                        "type": "integer", "minimum": 1, "maximum": 16, "default": 4,
                        "title": "settings.editor.tabSize", "x-order": 2
                    },
                    "insertSpaces": {
                        "type": "boolean", "default": true,
                        "title": "settings.editor.insertSpaces", "x-order": 3
                    },
                    "wordWrap": {
                        "type": "boolean", "default": false,
                        "title": "settings.editor.wordWrap", "x-order": 4
                    },
                    "lineNumbers": {
                        "type": "boolean", "default": true,
                        "title": "settings.editor.lineNumbers", "x-order": 5
                    },
                    "inlayHints": {
                        "type": "boolean", "default": true,
                        "title": "settings.editor.inlayHints", "x-order": 6
                    },
                    "stickyLines": {
                        "type": "boolean", "default": true,
                        "title": "settings.editor.stickyLines",
                        "description": "settings.editor.stickyLinesHint", "x-order": 7
                    },
                    "inlineSuggestions": {
                        "type": "boolean", "default": true,
                        "title": "settings.editor.inlineSuggestions",
                        "description": "settings.editor.inlineSuggestionsHint", "x-order": 8
                    },
                    "inlineNotes": {
                        "type": "boolean", "default": true,
                        "title": "settings.editor.inlineNotes",
                        "description": "settings.editor.inlineNotesHint", "x-order": 9
                    },
                    "colors": {
                        "type": "boolean", "default": true,
                        "title": "settings.editor.colors",
                        "description": "settings.editor.colorsHint", "x-order": 10
                    },
                    "overview": {
                        "type": "boolean", "default": true,
                        "title": "settings.editor.overview",
                        "description": "settings.editor.overviewHint", "x-order": 11
                    },
                    "minimap": {
                        "type": "boolean", "default": false,
                        "title": "settings.editor.minimap",
                        "description": "settings.editor.minimapHint", "x-order": 12
                    },
                    "indentGuides": {
                        "type": "boolean", "default": true,
                        "title": "settings.editor.indentGuides",
                        "description": "settings.editor.indentGuidesHint", "x-order": 13
                    },
                    "bracketColors": {
                        "type": "boolean", "default": true,
                        "title": "settings.editor.bracketColors",
                        "description": "settings.editor.bracketColorsHint", "x-order": 14
                    },
                    // How files are opened by the ending of their names; see file_types.rs.
                    "fileTypes": {
                        "type": "object",
                        "additionalProperties": { "type": "string" },
                        "default": {},
                        "title": "settings.editor.fileTypes",
                        "description": "settings.editor.fileTypesHint",
                        "x-control": "fileTypes", "x-order": 16
                    },
                    // Where the previews of files are shown, by the ending of their names.
                    "previews": {
                        "type": "object",
                        "additionalProperties": {
                            "type": "string", "enum": ["editor", "beside", "below", "only"]
                        },
                        "default": {},
                        "title": "settings.editor.previews",
                        "description": "settings.editor.previewsHint",
                        "x-control": "previews", "x-order": 17
                    },
                    // The words the TODO window lists.
                    "todoWords": {
                        "type": "array", "items": { "type": "string", "minLength": 1 },
                        "default": ["TODO", "FIXME"],
                        "title": "settings.editor.todoWords",
                        "description": "settings.editor.todoWordsHint", "x-order": 15
                    },
                    "autoSave": {
                        "type": "string", "enum": ["off", "leave", "pause"], "default": "leave",
                        "x-enumTitles": [
                            "settings.editor.autoSaves.off", "settings.editor.autoSaves.leave",
                            "settings.editor.autoSaves.pause"
                        ],
                        "title": "settings.editor.autoSave",
                        "description": "settings.editor.autoSaveHint", "x-order": 18
                    },
                    "selectOpened": {
                        "type": "boolean", "default": false,
                        "title": "settings.editor.selectOpened",
                        "description": "settings.editor.selectOpenedHint", "x-order": 19
                    }
                }
            }),
        ),
        (
            // The user's own live templates; see templates.rs.
            "templates",
            "settings.pages.templates",
            json!({
                "type": "object",
                "properties": {
                    "custom": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "abbreviation": { "type": "string", "minLength": 1 },
                                "description": { "type": "string" },
                                "body": { "type": "string", "minLength": 1 },
                                "extensions": { "type": "array", "items": { "type": "string", "minLength": 1 } }
                            },
                            "required": ["abbreviation", "body", "extensions"],
                            "additionalProperties": false
                        },
                        "default": [],
                        "x-control": "liveTemplates",
                        "title": "settings.templates.custom",
                        "description": "settings.templates.customHint", "x-order": 1
                    },
                    // The user's own kinds of new files; see file_templates.rs.
                    "files": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "title": { "type": "string", "minLength": 1 },
                                "file": { "type": "string", "minLength": 1 },
                                "body": { "type": "string" }
                            },
                            "required": ["title", "file", "body"],
                            "additionalProperties": false
                        },
                        "default": [],
                        "x-control": "fileTemplates",
                        "title": "settings.templates.files",
                        "description": "settings.templates.filesHint", "x-order": 2
                    }
                }
            }),
        ),
        (
            "system",
            "settings.pages.system",
            json!({
                "type": "object",
                "properties": {
                    "confirmQuit": {
                        "type": "boolean", "default": true,
                        "title": "settings.system.confirmQuit",
                        "description": "settings.system.confirmQuitHint", "x-order": 1
                    },
                    "reopenProjects": {
                        "type": "boolean", "default": true,
                        "title": "settings.system.reopenProjects", "x-order": 2
                    },
                    "hotExit": {
                        "type": "boolean", "default": true,
                        "title": "settings.system.hotExit",
                        "description": "settings.system.hotExitHint", "x-order": 3
                    },
                    "buildBeforeRun": {
                        "type": "boolean", "default": true,
                        "title": "settings.system.buildBeforeRun",
                        "description": "settings.system.buildBeforeRunHint", "x-order": 4
                    }
                }
            }),
        ),
        (
            // Which provider answers what for each language; see capability_routes.rs.
            "languages",
            "settings.pages.languages",
            json!({
                "type": "object",
                "properties": {
                    "routes": {
                        "type": "object",
                        "additionalProperties": {
                            "type": "object",
                            "additionalProperties": { "type": "string", "minLength": 1 }
                        },
                        "default": {},
                        "x-control": "capabilityRoutes",
                        "title": "settings.languages.routes",
                        "description": "settings.languages.routesHint", "x-order": 1
                    },
                    "shadow": {
                        "type": "boolean", "default": false,
                        "title": "settings.languages.shadow",
                        "description": "settings.languages.shadowHint", "x-order": 2
                    }
                }
            }),
        ),
        (
            // How downloads (JDKs, build tools, plugins) reach the network; see downloads.rs.
            "network",
            "settings.pages.network",
            json!({
                "type": "object",
                "properties": {
                    "proxyMode": {
                        "type": "string", "enum": ["none", "environment", "manual"], "default": "none",
                        "x-enumTitles": ["settings.network.proxy.none", "settings.network.proxy.environment", "settings.network.proxy.manual"],
                        "title": "settings.network.proxyMode",
                        "description": "settings.network.proxyModeHint", "x-order": 1
                    },
                    "downloads": {
                        "type": "string", "enum": ["ask", "always", "never"], "default": "ask",
                        "x-enumTitles": [
                            "settings.network.downloads.ask", "settings.network.downloads.always",
                            "settings.network.downloads.never"
                        ],
                        "title": "settings.network.downloads.title",
                        "description": "settings.network.downloads.hint", "x-order": 0
                    },
                    "proxyUrl": {
                        "type": "string", "default": "",
                        "title": "settings.network.proxyUrl",
                        "description": "settings.network.proxyUrlHint", "x-order": 2
                    },
                    "noProxy": {
                        "type": "array", "items": { "type": "string" },
                        "default": ["localhost", "127.0.0.1", "::1"],
                        "title": "settings.network.noProxy",
                        "description": "settings.network.noProxyHint", "x-order": 3
                    },
                    "caFiles": {
                        "type": "array", "items": { "type": "string" }, "default": [],
                        "title": "settings.network.caFiles",
                        "description": "settings.network.caFilesHint", "x-order": 4
                    },
                    "mirror": {
                        "type": "string",
                        "enum": ["none", "huaweicloud", "aliyun", "tencent", "tuna"], "default": "none",
                        "x-enumTitles": [
                            "settings.network.mirrors.none", "settings.network.mirrors.huaweicloud",
                            "settings.network.mirrors.aliyun", "settings.network.mirrors.tencent",
                            "settings.network.mirrors.tuna"
                        ],
                        "title": "settings.network.mirror",
                        "description": "settings.network.mirrorHint", "x-order": 5
                    },
                    "mirrorRules": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "from": { "type": "string", "minLength": 1 },
                                "to": { "type": "string", "minLength": 1 }
                            },
                            "required": ["from", "to"],
                            "additionalProperties": false
                        },
                        "default": [],
                        "title": "settings.network.mirrorRules",
                        "description": "settings.network.mirrorRulesHint", "x-order": 6
                    },
                    "mirrorsOnly": {
                        "type": "boolean", "default": false,
                        "title": "settings.network.mirrorsOnly",
                        "description": "settings.network.mirrorsOnlyHint", "x-order": 7
                    },
                    "rateLimit": {
                        "type": "integer", "minimum": 0, "default": 0,
                        "title": "settings.network.rateLimit",
                        "description": "settings.network.rateLimitHint", "x-order": 8
                    },
                    "checkUrl": {
                        "type": "string", "minLength": 1, "default": "https://repo1.maven.org/maven2/",
                        "x-control": "networkCheck",
                        "title": "settings.network.check",
                        "description": "settings.network.checkHint", "x-order": 9
                    }
                }
            }),
        ),
        (
            // What may be sent to models; see ai_egress.rs. A project's `.devforge/ai.toml`
            // and an organization's policy can only narrow these.
            "ai",
            "settings.pages.ai",
            json!({
                "type": "object",
                "x-groups": [
                    { "id": "models", "title": "settings.ai.groups.models" },
                    { "id": "agent", "title": "settings.ai.groups.agent" },
                    { "id": "limits", "title": "settings.ai.groups.limits" },
                    { "id": "tools", "title": "settings.ai.groups.tools" },
                    { "id": "organization", "title": "settings.ai.groups.organization" }
                ],
                "properties": {
                    // `{role: {provider, model, effort?}}`; the page lists the roles.
                    "roles": {
                        "type": "object",
                        "additionalProperties": {
                            "type": "object",
                            "properties": {
                                "provider": { "type": "string", "minLength": 1 },
                                "model": { "type": "string", "minLength": 1 },
                                "effort": { "type": "string", "enum": ["low", "medium", "high", "xhigh", "max"] }
                            },
                            "required": ["provider", "model"],
                            "additionalProperties": false
                        },
                        "default": {},
                        "x-control": "aiRoles",
                        "x-group": "models",
                        "title": "settings.ai.roles",
                        "description": "settings.ai.rolesHint", "x-order": 0
                    },
                    "enabled": {
                        "type": "boolean", "default": true,
                        "x-group": "models",
                        "title": "settings.ai.enabled",
                        "description": "settings.ai.enabledHint", "x-order": -1
                    },
                    "web": {
                        "type": "boolean", "default": false,
                        "x-group": "tools",
                        "title": "settings.ai.web",
                        "description": "settings.ai.webHint", "x-order": 2
                    },
                    "searchUrl": {
                        "type": "string", "default": "",
                        "x-group": "tools",
                        "title": "settings.ai.searchUrl",
                        "description": "settings.ai.searchUrlHint", "x-order": 3
                    },
                    // Never from a project: see ai_web.rs.
                    "privateHosts": {
                        "type": "array", "items": { "type": "string", "minLength": 1 }, "default": [],
                        "x-group": "tools",
                        "title": "settings.ai.privateHosts",
                        "description": "settings.ai.privateHostsHint", "x-order": 4
                    },
                    "agentMode": {
                        "type": "string", "enum": ["ask", "plan", "edit", "auto"], "default": "edit",
                        "x-enumTitles": ["settings.ai.modes.ask", "settings.ai.modes.plan", "settings.ai.modes.edit", "settings.ai.modes.auto"],
                        "x-group": "agent",
                        "title": "settings.ai.agentMode",
                        "description": "settings.ai.agentModeHint", "x-order": 4
                    },
                    "terminal": {
                        "type": "array", "items": { "type": "string", "minLength": 1 }, "default": [],
                        "x-group": "agent",
                        "title": "settings.ai.terminal",
                        "description": "settings.ai.terminalHint", "x-order": 5
                    },
                    // Relative to the project; see ai_folder.rs.
                    "agentFolder": {
                        "type": "string", "default": ".devforge",
                        "x-control": "agentFolder",
                        "x-group": "agent",
                        "title": "settings.ai.agentFolder",
                        "description": "settings.ai.agentFolderHint", "x-order": 7
                    },
                    // A full path of this computer; see ai_personal.rs.
                    "personalFolder": {
                        "type": "string", "default": "",
                        "x-control": "personalFolder",
                        "x-group": "agent",
                        "title": "settings.ai.personalFolder",
                        "description": "settings.ai.personalFolderHint", "x-order": 8
                    },
                    // Holds nothing itself; see ai_extras.rs.
                    "extras": {
                        "type": "null", "default": null,
                        "x-control": "agentExtras",
                        "x-group": "agent",
                        "title": "settings.ai.extras",
                        "description": "settings.ai.extrasHint", "x-order": 6
                    },
                    // The files of the agents that may change files; set in the list above. Never
                    // from a project: it would allow its own. See ai_subagents.rs.
                    "changingAgents": {
                        "type": "array", "items": { "type": "string" },
                        "default": [], "x-hidden": true, "x-group": "agent",
                        "title": "settings.ai.extras"
                    },
                    // The files of the skills, commands and agents that are turned off, likewise.
                    "extrasOff": {
                        "type": "array", "items": { "type": "string" },
                        "default": [], "x-hidden": true, "x-group": "agent",
                        "title": "settings.ai.extras"
                    },
                    "notify": {
                        "type": "boolean", "default": true,
                        "x-group": "agent",
                        "title": "settings.ai.notify",
                        "description": "settings.ai.notifyHint", "x-order": 10
                    },
                    // By "<provider> <model>"; see ai_egress.rs.
                    "contextSizes": {
                        "type": "object",
                        "additionalProperties": { "type": "integer", "minimum": 16000 },
                        "default": {},
                        "x-control": "contextSizes",
                        "x-group": "models",
                        "title": "settings.ai.contextSizes",
                        "description": "settings.ai.contextSizesHint", "x-order": 5
                    },
                    // By "<provider> <model>", for a million tokens; see prices.ts and ai_spending.rs.
                    "prices": {
                        "type": "object",
                        "additionalProperties": {
                            "type": "object",
                            "properties": {
                                "input": { "type": "number", "minimum": 0 },
                                "cached": { "type": "number", "minimum": 0 },
                                "output": { "type": "number", "minimum": 0 },
                                "currency": { "type": "string", "maxLength": 8 }
                            },
                            "required": ["input", "output"]
                        },
                        "default": {},
                        "x-control": "modelPrices",
                        "x-group": "models",
                        "title": "settings.ai.prices",
                        "description": "settings.ai.pricesHint", "x-order": 7
                    },
                    // See ai_spending.rs; 0 is no limit.
                    "sessionTokens": {
                        "type": "integer", "minimum": 0, "default": 0,
                        "x-group": "limits",
                        "title": "settings.ai.sessionTokens",
                        "description": "settings.ai.sessionTokensHint", "x-order": 1
                    },
                    "dayTokens": {
                        "type": "integer", "minimum": 0, "default": 0,
                        "x-group": "limits",
                        "title": "settings.ai.dayTokens",
                        "description": "settings.ai.dayTokensHint", "x-order": 2
                    },
                    "sessionCost": {
                        "type": "number", "minimum": 0, "default": 0,
                        "x-group": "limits",
                        "title": "settings.ai.sessionCost",
                        "description": "settings.ai.sessionCostHint", "x-order": 3
                    },
                    "dayCost": {
                        "type": "number", "minimum": 0, "default": 0,
                        "x-group": "limits",
                        "title": "settings.ai.dayCost",
                        "description": "settings.ai.dayCostHint", "x-order": 4
                    },
                    "saveBodies": {
                        "type": "boolean", "default": false,
                        "x-group": "models",
                        "title": "settings.ai.saveBodies",
                        "description": "settings.ai.saveBodiesHint", "x-order": 6
                    },
                    // See ai_sandbox.rs.
                    "sandbox": {
                        "type": "string", "enum": ["auto", "off", "project", "hosts", "offline"], "default": "auto",
                        "x-enumTitles": ["settings.ai.sandboxes.auto", "settings.ai.sandboxes.off", "settings.ai.sandboxes.project", "settings.ai.sandboxes.hosts", "settings.ai.sandboxes.offline"],
                        "x-group": "agent",
                        "title": "settings.ai.sandbox",
                        "description": "settings.ai.sandboxHint", "x-order": 6
                    },
                    // See ai_gateway.rs.
                    "sandboxHosts": {
                        "type": "array", "items": { "type": "string", "minLength": 1 }, "default": [],
                        "x-group": "agent",
                        "title": "settings.ai.sandboxHosts",
                        "description": "settings.ai.sandboxHostsHint", "x-order": 6
                    },
                    // See ai_hooks.rs. Never from a project: it would run what it likes.
                    "hooks": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "when": {
                                    "type": "string",
                                    "enum": ["start", "prompt", "before", "changed", "compact", "done"]
                                },
                                "command": { "type": "string", "minLength": 1 },
                                "files": { "type": "string" },
                                "tools": { "type": "string" }
                            },
                            "required": ["when", "command"],
                            "additionalProperties": false
                        },
                        "default": [],
                        "x-control": "agentHooks",
                        "x-group": "agent",
                        "title": "settings.ai.hooks",
                        "description": "settings.ai.hooksHint", "x-order": 9
                    },
                    // `{name: {command, args?, env?, cwd?} | {url, headers?}}`; see ai_mcp.rs.
                    "mcpServers": {
                        "type": "object",
                        "additionalProperties": { "type": "object" },
                        "default": {},
                        "x-group": "tools",
                        "title": "settings.ai.mcpServers",
                        "description": "settings.ai.mcpServersHint", "x-order": 7
                    },
                    // Whether the model is told only the names of the servers' tools; ai_mcp.rs.
                    "toolsOnDemand": {
                        "type": "string", "enum": ["auto", "always", "never"], "default": "auto",
                        "x-enumTitles": [
                            "settings.ai.onDemand.auto", "settings.ai.onDemand.always",
                            "settings.ai.onDemand.never"
                        ],
                        "x-group": "tools",
                        "title": "settings.ai.toolsOnDemand",
                        "description": "settings.ai.toolsOnDemandHint", "x-order": 8
                    },
                    // Where installed agents are; found by themselves when null (ai_installed.rs).
                    "claudeProgram": {
                        "type": ["string", "null"], "default": null,
                        "x-choices": "file", "x-detect": "platform", "x-group": "tools",
                        "title": "settings.ai.claudeProgram",
                        "description": "settings.ai.agentProgramHint", "x-order": 9
                    },
                    "codexProgram": {
                        "type": ["string", "null"], "default": null,
                        "x-choices": "file", "x-detect": "platform", "x-group": "tools",
                        "title": "settings.ai.codexProgram",
                        "description": "settings.ai.agentProgramHint", "x-order": 10
                    },
                    "opencodeProgram": {
                        "type": ["string", "null"], "default": null,
                        "x-choices": "file", "x-detect": "platform", "x-group": "tools",
                        "title": "settings.ai.opencodeProgram",
                        "description": "settings.ai.agentProgramHint", "x-order": 11
                    },
                    // Whether what was said with them before is read (ai_history.rs).
                    "agentHistory": {
                        "type": "boolean", "default": false, "x-group": "tools",
                        "title": "settings.ai.agentHistory",
                        "description": "settings.ai.agentHistoryHint", "x-order": 12
                    },
                    // Which agent the Agent window works with: "" for the IDE's own.
                    "agent": {
                        "type": "string", "default": "", "x-hidden": true, "x-group": "tools",
                        "title": "settings.ai.agent"
                    },
                    // The model chosen for each agent, by its id: chosen in that window.
                    "agentModels": {
                        "type": "object", "additionalProperties": { "type": "string" },
                        "default": {}, "x-hidden": true, "x-group": "tools",
                        "title": "settings.ai.agentModels"
                    },
                    // `{name: {command, args?, env?}}`; see ai_acp.rs.
                    "externalAgents": {
                        "type": "object",
                        "additionalProperties": {
                            "type": "object",
                            "properties": {
                                "command": { "type": "string", "minLength": 1 },
                                "args": { "type": "array", "items": { "type": "string" } },
                                "env": { "type": "object", "additionalProperties": { "type": "string" } }
                            },
                            "required": ["command"],
                            "additionalProperties": false
                        },
                        "default": {},
                        "x-group": "tools",
                        "title": "settings.ai.externalAgents",
                        "description": "settings.ai.externalAgentsHint", "x-order": 13
                    }
                }
            }),
        ),
        (
            // Anonymous usage statistics and crash reports; see telemetry.rs.
            "telemetry",
            "settings.pages.telemetry",
            json!({
                "type": "object",
                "properties": {
                    "usage": {
                        "type": "boolean", "default": false,
                        "x-control": "telemetryUsage",
                        "title": "settings.telemetry.usage",
                        "description": "settings.telemetry.usageHint", "x-order": 1
                    },
                    "crashes": {
                        "type": "boolean", "default": false,
                        "title": "settings.telemetry.crashes",
                        "description": "settings.telemetry.crashesHint", "x-order": 2
                    }
                }
            }),
        ),
        (
            // How the application updates itself; see updater.rs.
            "updates",
            "settings.pages.updates",
            json!({
                "type": "object",
                "properties": {
                    "channel": {
                        "type": "string", "enum": ["stable", "beta", "nightly"], "default": "stable",
                        "x-enumTitles": ["settings.updates.channels.stable", "settings.updates.channels.beta", "settings.updates.channels.nightly"],
                        "x-control": "updateChannel",
                        "title": "settings.updates.channel",
                        "description": "settings.updates.channelHint", "x-order": 1
                    },
                    "checkAutomatically": {
                        "type": "boolean", "default": true,
                        "title": "settings.updates.checkAutomatically",
                        "description": "settings.updates.checkAutomaticallyHint", "x-order": 2
                    }
                }
            }),
        ),
        (
            // Plugin repositories besides the official one; see marketplace.rs.
            "marketplace",
            "settings.pages.marketplace",
            json!({
                "type": "object",
                "properties": {
                    "repositories": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string", "minLength": 1 },
                                "url": { "type": "string", "minLength": 1 },
                                "root": { "type": "string", "minLength": 1 }
                            },
                            "required": ["name", "url", "root"],
                            "additionalProperties": false
                        },
                        "default": [],
                        "title": "settings.marketplace.repositories",
                        "description": "settings.marketplace.repositoriesHint", "x-order": 1
                    },
                    "notSuggested": {
                        "type": "array", "items": { "type": "string" }, "default": [],
                        "title": "settings.marketplace.notSuggested",
                        "description": "settings.marketplace.notSuggestedHint", "x-order": 2
                    }
                }
            }),
        ),
        (
            // Where shared index bundles come from; see shared_indexes.rs.
            "indexes",
            "settings.pages.indexes",
            json!({
                "type": "object",
                "properties": {
                    "sharedUrl": {
                        "type": "string", "default": "",
                        "title": "settings.indexes.sharedUrl",
                        "description": "settings.indexes.sharedUrlHint", "x-order": 1
                    }
                }
            }),
        ),
    ]
}

fn read_values(file: &Path) -> Result<BTreeMap<String, Value>> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => {
            return Err(Error::new("settings.file.unreadable")
                .with("path", file.display().to_string())
                .with("reason", e.to_string()));
        }
    };
    serde_json::from_str(&text).map_err(|e| {
        Error::new("settings.file.invalid")
            .with("path", file.display().to_string())
            .with("reason", e.to_string())
    })
}

/// Leaves out what is kept as a setting but set elsewhere (`x-hidden`).
fn shown_only(page: &mut PageContent) {
    page.properties
        .retain(|property| property.schema["x-hidden"] != true);
}

impl SettingsService {
    /// Settings with the platform's pages, the user's values read from `file` if given.
    pub fn new(platform: &PluginId, file: Option<PathBuf>) -> Result<Self> {
        let bus = MessageBus::new("settings");
        let settings = Settings::new(Arc::clone(&bus));
        let scope = Scope::root("settings");
        let listeners: Arc<Listeners> = Arc::default();
        let notify = Arc::clone(&listeners);
        let key_observers: Arc<KeyObservers> = Arc::default();
        let observers = Arc::clone(&key_observers);
        bus.subscribe(
            &SETTINGS_CHANGED,
            &scope,
            move |change: &SettingsChanged| {
                notify.notify(CHANGED, json!({ "keys": change.keys }));
                for observer in lock(&observers.0).iter() {
                    observer(&change.keys);
                }
            },
        )?;
        let service = Self {
            settings,
            pages: RwLock::new(Vec::new()),
            file,
            saving: Mutex::new(()),
            listeners,
            key_observers,
            scope,
            plugin_scopes: Mutex::new(BTreeMap::new()),
        };
        for (id, title, schema) in platform_pages() {
            service.add_page(platform, id, title, None, id, &schema)?;
        }
        if let Some(file) = &service.file {
            match read_values(file) {
                Ok(values) => {
                    service.settings.load_layer(Layer::User, values)?;
                }
                // A damaged file must not stop the IDE; its values stay unused until rewritten.
                Err(error) => {
                    tracing::warn!(code = error.code(), %error, "user settings unreadable")
                }
            }
        }
        Ok(service)
    }

    pub fn settings(&self) -> &Arc<Settings> {
        &self.settings
    }

    /// Declares the settings of `section` and shows them on page `id`.
    pub fn add_page(
        &self,
        plugin: &PluginId,
        id: &str,
        title: &str,
        parent: Option<&str>,
        section: &str,
        schema: &Value,
    ) -> Result<()> {
        let scope = Arc::clone(
            lock(&self.plugin_scopes)
                .entry(plugin.clone())
                .or_insert_with(|| self.scope.child(plugin.as_str())),
        );

        self.settings.declare(plugin, &scope, section, schema)?;
        let mut pages = self.pages.write().unwrap_or_else(|p| p.into_inner());
        pages.retain(|page| page.info.id != id);
        pages.push(Page {
            info: PageInfo {
                id: id.to_string(),
                plugin: plugin.clone(),
                title: title.to_string(),
                parent: parent.map(ToString::to_string),
                group: None,
                groups: schema
                    .get("x-groups")
                    .and_then(|groups| serde_json::from_value(groups.clone()).ok())
                    .unwrap_or_default(),
                module: None,
                sdks: false,
            },
            section: section.to_string(),
            schema: schema.clone(),
        });
        Ok(())
    }

    /// Shows the settings of page `id` in `group` of its parent.
    pub fn group_page(&self, id: &str, group: &str) {
        let mut pages = self.pages.write().unwrap_or_else(|p| p.into_inner());
        if let Some(page) = pages.iter_mut().find(|page| page.info.id == id) {
            page.info.group = Some(group.to_string());
        }
    }

    /// Shows page `id`, which `plugin` draws itself with `module`; it declares no settings.
    pub fn add_module_page(&self, plugin: &PluginId, info: PageInfo) {
        let mut pages = self.pages.write().unwrap_or_else(|p| p.into_inner());
        pages.retain(|page| page.info.id != info.id);
        pages.push(Page {
            info: PageInfo {
                plugin: plugin.clone(),
                ..info
            },
            section: String::new(),
            schema: Value::Null,
        });
    }

    /// Takes a plugin's pages and declarations away. Its stored values stay in the file, so
    /// they apply again if it comes back.
    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.pages
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|page| &page.info.plugin != plugin);
        if let Some(scope) = lock(&self.plugin_scopes).remove(plugin) {
            scope.dispose();
        }
    }

    pub fn pages(&self) -> Vec<PageInfo> {
        self.pages
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .map(|page| page.info.clone())
            .collect()
    }

    pub fn page(&self, id: &str) -> Result<PageContent> {
        let page = self
            .pages
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|page| page.info.id == id)
            .cloned()
            .ok_or_else(|| Error::new("settings.page.unknown").with("page", id))?;
        let mut properties: Vec<Property> = page
            .schema
            .get("properties")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(name, schema)| {
                let key = format!("{}.{name}", page.section);
                let inspection = self.settings.inspect(&key)?;
                Some(Property {
                    invalid: inspection.invalid.contains(&Layer::User),
                    value: inspection.effective,
                    source: inspection.source,
                    locked: inspection.locked,
                    schema: schema.clone(),
                    key,
                })
            })
            .collect();
        properties.sort_by(|a, b| {
            let order = |p: &Property| {
                p.schema
                    .get("x-order")
                    .and_then(Value::as_f64)
                    .unwrap_or(f64::MAX)
            };
            order(a)
                .total_cmp(&order(b))
                .then_with(|| a.key.cmp(&b.key))
        });
        Ok(PageContent {
            info: page.info,
            properties,
        })
    }

    /// Every page drawn from settings, for searching them all.
    pub fn all_pages(&self) -> Vec<PageContent> {
        self.pages()
            .into_iter()
            .filter(|page| page.module.is_none())
            .filter_map(|page| self.page(&page.id).ok())
            .collect()
    }

    /// The setting `key` as a settings page shows it, with the plugin whose messages name it.
    pub fn property(&self, key: &str) -> Option<(PluginId, Property)> {
        let pages = self.pages.read().unwrap_or_else(|p| p.into_inner());
        pages.iter().find_map(|page| {
            let name = key.strip_prefix(&format!("{}.", page.section))?;
            let schema = page.schema.get("properties")?.get(name)?.clone();
            let inspection = self.settings.inspect(key)?;
            Some((
                page.info.plugin.clone(),
                Property {
                    invalid: inspection.invalid.contains(&Layer::User),
                    value: inspection.effective,
                    source: inspection.source,
                    locked: inspection.locked,
                    schema,
                    key: key.to_string(),
                },
            ))
        })
    }

    /// The values the user set.
    pub fn user_values(&self) -> BTreeMap<String, Value> {
        self.settings.export_layer(Layer::User)
    }

    /// Sets each of `values` the settings accept and saves once; returns the keys refused.
    /// Keys no plugin declares now are kept for when one does, as in the settings file.
    pub fn import(&self, values: BTreeMap<String, Value>) -> Result<Vec<String>> {
        let mut refused = Vec::new();
        for (key, value) in values {
            if self.settings.set(Layer::User, &key, Some(value)).is_err() {
                refused.push(key);
            }
        }
        self.save()?;
        Ok(refused)
    }

    /// Stores the user's value for `key` (`Null` returns it to its default) and saves.
    pub fn set(&self, key: &str, value: Value) -> Result<()> {
        let value = (!value.is_null()).then_some(value);
        self.settings.set(Layer::User, key, value)?;
        self.save()
    }

    fn save(&self) -> Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let _saving = lock(&self.saving);
        let values = self.settings.export_layer(Layer::User);
        let text = serde_json::to_string_pretty(&values)
            .map_err(|e| Error::new("settings.file.unwritable").with("reason", e.to_string()))?;
        let failed = |e: std::io::Error| {
            Error::new("settings.file.unwritable")
                .with("path", file.display().to_string())
                .with("reason", e.to_string())
        };
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(failed)?;
        }
        // Written next to the file and moved over it, so a crash never leaves half a file.
        let temporary = file.with_extension("json.tmp");
        std::fs::write(&temporary, format!("{text}\n")).map_err(failed)?;
        std::fs::rename(&temporary, file).map_err(failed)
    }

    /// The effective values of `keys`; unknown keys are left out.
    pub fn values(&self, keys: &[String]) -> BTreeMap<String, Value> {
        keys.iter()
            .filter_map(|key| self.settings.get(key).map(|value| (key.clone(), value)))
            .collect()
    }

    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    /// Calls `observer` whenever settings change.
    pub fn observe(&self, observer: impl Fn() + Send + Sync + 'static) {
        self.listeners.observe(observer);
    }

    /// Calls `observer` with the keys whose values changed, whenever some do.
    pub fn observe_keys(&self, observer: impl Fn(&[String]) + Send + Sync + 'static) {
        lock(&self.key_observers.0).push(Box::new(observer));
    }

    /// The plugin that declared `key`.
    pub fn owner(&self, key: &str) -> Option<PluginId> {
        self.settings.inspect(key).and_then(|found| found.owner)
    }

    /// The keys `plugin` declared.
    pub fn keys_of(&self, plugin: &PluginId) -> Vec<String> {
        self.settings
            .keys()
            .into_iter()
            .filter(|key| self.owner(key).as_ref() == Some(plugin))
            .collect()
    }

    /// Tells each plugin which of its settings changed among `keys`, with `send(plugin, event)`.
    pub fn tell_owners(&self, keys: &[String], send: impl Fn(&PluginId, &Value)) {
        let mut by_owner: BTreeMap<PluginId, Vec<&String>> = BTreeMap::new();
        for key in keys {
            if let Some(owner) = self.owner(key) {
                by_owner.entry(owner).or_default().push(key);
            }
        }
        for (owner, keys) in by_owner {
            send(&owner, &json!({ "keys": keys }));
        }
    }

    /// `settings/get` and `settings/set` from `plugin`'s code: only on the settings it
    /// declared, others failing with `settings.not-owner` (`key`).
    pub fn plugin_request(&self, plugin: &PluginId, method: &str, params: Value) -> Result<Value> {
        let owned = |key: &str| {
            if self.owner(key).as_ref() == Some(plugin) {
                Ok(())
            } else {
                Err(Error::new("settings.not-owner").with("key", key))
            }
        };
        match method {
            "settings/get" => {
                let params: PluginGetParams = if params.is_null() {
                    PluginGetParams::default()
                } else {
                    from_value(params)?
                };
                let keys = match params.keys {
                    Some(keys) => {
                        for key in &keys {
                            owned(key)?;
                        }
                        keys
                    }
                    None => self.keys_of(plugin),
                };
                to_value(&self.values(&keys))
            }
            "settings/set" => {
                let params: SetParams = from_value(params)?;
                owned(&params.key)?;
                self.set(&params.key, params.value)?;
                Ok(Value::Null)
            }
            _ => Err(Error::new("process.rpc.method-not-found").with("method", method)),
        }
    }

    /// Adds the `settings/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("settings/pages", move |_params, _context| {
            to_value(&this.pages())
        })?;
        let all = Arc::clone(self);
        router.request("settings/all", move |_params, _context| {
            let mut pages = all.all_pages();
            pages.iter_mut().for_each(shown_only);
            to_value(&pages)
        })?;
        let this = Arc::clone(self);
        router.request("settings/page", move |params, _context| {
            let params: PageParams = from_value(params)?;
            let mut page = this.page(&params.id)?;
            shown_only(&mut page);
            to_value(&page)
        })?;
        let this = Arc::clone(self);
        router.request("settings/set", move |params, _context| {
            let params: SetParams = from_value(params)?;
            this.set(&params.key, params.value)?;
            Ok(Value::Null)
        })?;
        let this = Arc::clone(self);
        router.request("settings/get", move |params, _context| {
            let params: GetParams = from_value(params)?;
            to_value(&this.values(&params.keys))
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "settings_test.rs"]
mod tests;
