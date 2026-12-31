//! Installed plugins in the desktop core.
//!
//! At start the shell reads the plugins it ships and the ones the user installed (a user's copy
//! of a plugin wins over the shipped one) and hands them to the plugin manager, which resolves
//! them against each other and the platform and keeps their lifecycle. Every plugin that
//! resolves contributes what its manifest declares, without running any of its code: its
//! messages (or, for a language pack, its translations), settings, actions and action groups,
//! tool windows, grammars and status bar widgets.
//!
//! After every change (install, update, enable, disable, uninstall, roll back) the shell
//! reconciles: contributions of plugins that stopped contributing, or changed version, are
//! taken back, and those of plugins that started are applied. The plugin manager window drives
//! these changes over `plugins/*`.
//!
//! Plugin code runs on the process runtime: a plugin's executable, started when its UI module
//! first calls it (`pluginBackend/call`, see `backends.rs`) and stopped when the plugin is
//! disabled, uninstalled or updated. Commands of plugins still show disabled in menus until
//! commands are routed to plugin code too.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use devforge_base::{Error, PluginId, Result};
use devforge_core::{ActionDef, GroupDef, MenuRegistry, Placement, WhenExpr};
use devforge_ext::{ExtensionRegistry, MessageBus, Scope};
use devforge_i18n::{Messages, SOURCE_LOCALE, parse_messages};
use devforge_plugin_manager::{
    ChangeOutcome, DisabledList, EntitlementProvider, InstallReason, InstalledPlugin, Journal,
    Origin, PluginDirs, PluginInstance, PluginManager, PluginRecord, PluginRegistry, PluginState,
    RuntimeLoaders, StagedPlugin, Staging, Target, UpdateFiles, added_permissions, check_path,
    kept_version, read_language_pack, scan_installed,
};
use devforge_plugin_manifest::{ActionDecl, Manifest, Permissions, Runtime, SettingsDecl};
use devforge_plugin_resolver::Environment;
use devforge_plugin_sign::{TrustLevel, TrustStore, verify_package};
use devforge_process_host::{HostHandler, NoHost, ProcessLoader};
use devforge_protocol::{Endpoint, Router};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::accounts::{ACCOUNT_POINT, Accounts, provider_def as account_def};
use crate::annotations::{ANNOTATOR_POINT, Annotators, annotator_def};
use crate::capability_routes::{CAPABILITY_ROUTE_POINT, route_def};
use crate::change_trackers::{ChangeTrackers, TRACKER_POINT, tracker_def};
use crate::code_blocks::{CODE_BLOCK_POINT, CodeBlockDef, CodeBlocks};
use crate::console_filters::{CONSOLE_FILTER_POINT, ConsoleFilters, console_filter};
use crate::coverage::{COVERAGE_POINT, measurer};
use crate::debugger::{DEBUG_ADAPTER_POINT, DebugAdapters, adapter_def};
use crate::declared_indexes::{DeclaredIndexes, FILE_INDEX_POINT, index_def};
use crate::editor_keys::{EDITOR_KEYS_POINT, EditorKeys, EditorKeysDef};
use crate::execution_targets::{EXECUTION_TARGET_POINT, target_type};
use crate::file_checkers::{FILE_CHECKER_POINT, FileCheckers, checker_def};
use crate::file_editors::{FILE_EDITOR_POINT, FileEditorDef, FileEditors};
use crate::file_operations::{FILE_OPERATION_POINT, FileOperations, operation_def};
use crate::file_styles::{FILE_STYLE_POINT, FileStyles, style_def};
use crate::file_systems::{FILE_SYSTEM_POINT, FileSystems, file_system};
use crate::formatters::{FORMATTER_POINT, Formatters, formatter_def};
use crate::generators::{GENERATOR_POINT, Generators};
use crate::grammars::{GrammarDef, Grammars};
use crate::i18n::Translations;
use crate::icon_themes::{IconThemeDef, IconThemeInfo, IconThemes};
use crate::injection::{INJECTOR_POINT, injector_def};
use crate::key_schemes::{KEYMAP_POINT, KeySchemes, SchemeDef, SchemeInfo};
use crate::language_servers::{LANGUAGE_SERVER_POINT, LanguageServers, server_def};
use crate::language_services::{SERVICE_POINT, service_def};
use crate::languages::{LANGUAGE_POINT, Languages, language_def};
use crate::libraries::{Libraries, PROJECT_LIBRARIES_POINT, libraries_def};
use crate::markers::{MARKER_POINT, Markers, marker_def};
use crate::new_projects::{NewProjects, PROJECT_GENERATOR_POINT, generator_def};
use crate::plugin_files::PluginFiles;
use crate::plugin_resources::PluginResources;
use crate::projects::Shell;
use crate::run_configurations::{
    BUILD_SYSTEM_POINT, RUN_CONFIGURATION_TYPE_POINT, RunTypes, build_system, type_def,
};
use crate::sessions::{Listeners, from_value, lock, to_value};
use crate::settings::{PageInfo, PageModule, SettingsService};
use crate::structure::{STRUCTURE_POINT, Structures, file_provider, provider_def};
use crate::stub_indexes::STUB_INDEX_POINT;
use crate::symbols::{GOTO_SYMBOL_POINT, SymbolSources, symbol_source};
use crate::templates::{TEMPLATE_POINT, Templates, template_set};
use crate::themes::{ThemeDef, ThemeInfo, Themes};
use crate::views::{ViewNode, Views, read_view};
use crate::workbench::{Alignment, Anchor, StatusBarWidget, ToolWindow, Workbench};
use crate::workspace::{PROJECT_IMPORTER_POINT, Workspaces, importer_def};

/// Extension points of the platform that take declarative contributions.
pub const ACTION_GROUP_POINT: &str = "org.devlive.devforge.platform.actionGroup";
pub const TOOL_WINDOW_POINT: &str = "org.devlive.devforge.platform.toolWindow";
pub const STATUS_BAR_WIDGET_POINT: &str = "org.devlive.devforge.platform.statusBarWidget";
pub const THEME_POINT: &str = "org.devlive.devforge.platform.theme";
pub const ICON_THEME_POINT: &str = "org.devlive.devforge.platform.iconTheme";
pub const TEXTMATE_GRAMMAR_POINT: &str = "org.devlive.devforge.platform.textmateGrammar";
/// A settings page a plugin draws with its own UI module.
pub const SETTINGS_PAGE_POINT: &str = "org.devlive.devforge.platform.settingsPage";

/// Sent to every session when plugins changed.
pub const CHANGED: &str = "plugins/changed";
/// The event running plugins get (`{window, project}`) when a window shows a project.
pub const PROJECT_OPENED: &str = "platform.project.opened";
/// The event running plugins get (`{window, path}`) when a window opens a file of the disk in
/// an editor.
pub const DOCUMENT_OPENED: &str = "platform.document.opened";
/// The event running plugins get (`{path}`) after a file of the disk was saved from its editor.
pub const DOCUMENT_SAVED: &str = "platform.document.saved";

/// Where a plugin's own messages live, one file per locale.
const LOCALES_DIR: &str = "locales";

/// The services plugins contribute to.
#[derive(Debug, Clone)]
pub struct Targets {
    pub translations: Arc<Translations>,
    pub menus: Arc<MenuRegistry>,
    pub workbench: Arc<Workbench>,
    pub grammars: Arc<Grammars>,
    pub themes: Arc<Themes>,
    pub icon_themes: Arc<IconThemes>,
    pub views: Arc<Views>,
    pub files: Arc<PluginFiles>,
    pub settings: Arc<SettingsService>,
    pub structures: Arc<Structures>,
    pub formatters: Arc<Formatters>,
    pub file_styles: Arc<FileStyles>,
    pub file_checkers: Arc<FileCheckers>,
    pub inline_completions: Arc<crate::inline_completions::InlineCompletions>,
    pub annotators: Arc<Annotators>,
    pub editor_keys: Arc<EditorKeys>,
    pub file_editors: Arc<FileEditors>,
    pub code_blocks: Arc<CodeBlocks>,
    pub file_operations: Arc<FileOperations>,
    pub key_schemes: Arc<KeySchemes>,
    pub change_trackers: Arc<ChangeTrackers>,
    pub accounts: Arc<Accounts>,
    pub markers: Arc<Markers>,
    pub console_filters: Arc<ConsoleFilters>,
    pub new_projects: Arc<NewProjects>,
    pub generators: Arc<Generators>,
    pub templates: Arc<Templates>,
    pub workspaces: Arc<Workspaces>,
    pub run_types: Arc<RunTypes>,
    pub languages: Arc<Languages>,
    pub indexes: Arc<DeclaredIndexes>,
    pub symbols: Arc<SymbolSources>,
    pub file_systems: Arc<FileSystems>,
    pub file_templates: Arc<crate::file_templates::FileTemplates>,
    pub onboarding_steps: Arc<crate::onboarding::Steps>,
    pub ai: Arc<devforge_ai::Ai>,
    pub ai_context: Arc<crate::ai_context::AiContext>,
    pub ai_approvals: Arc<crate::ai_agent::ApprovalPolicies>,
    pub ai_background: Arc<crate::ai_background::Background>,
    pub ai_tools: Arc<crate::ai_plugin_tools::PluginTools>,
    pub file_decorations: Arc<crate::file_decorations::FileDecorations>,
}

/// One plugin as `plugins/list` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginSummary {
    pub id: PluginId,
    /// Translation key in the plugin's messages.
    pub name: String,
    /// The name in the active locale; never the bare key while the plugin ships the text.
    pub label: String,
    pub version: String,
    pub state: PluginState,
    pub origin: Origin,
    /// Why it does not contribute, if it does not.
    pub problem: Option<Error>,
    /// Whether the user may remove it (it is not shipped with the application).
    pub removable: bool,
    /// The version a rollback returns to, if one is kept.
    pub rollback: Option<String>,
    /// Where its settings are shown when they are part of another page.
    pub settings: Option<SettingsPlace>,
    /// The extension points it contributes to, also while it cannot work.
    pub offers: Vec<String>,
}

/// The part of a settings page that shows a plugin's settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPlace {
    pub page: String,
    pub group: String,
    /// What they are called, in the active locale.
    pub label: String,
}

/// What a change did, for the page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeReport {
    /// Whether it took effect now.
    pub applied: bool,
    /// Whether it waits for a restart.
    pub restart_required: bool,
    /// Other plugins the change stopped, started or switched with it.
    pub cascade: Vec<PluginId>,
    /// What went wrong on the side, or why a restart is needed.
    pub problems: Vec<Error>,
}

impl ChangeReport {
    fn of(outcome: ChangeOutcome) -> Self {
        match outcome {
            ChangeOutcome::Applied { cascade, failed } => Self {
                applied: true,
                restart_required: false,
                cascade: cascade.into_iter().collect(),
                problems: failed,
            },
            ChangeOutcome::RestartRequired { reasons } => Self {
                applied: false,
                restart_required: true,
                cascade: Vec::new(),
                problems: reasons,
            },
            ChangeOutcome::PendingRestart { problems } => Self {
                applied: false,
                restart_required: true,
                cascade: Vec::new(),
                problems,
            },
        }
    }
}

/// A package checked and waiting for the user to confirm its installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageInfo {
    /// Names the staged package in `plugins/install` and `plugins/discard`.
    pub token: String,
    pub id: PluginId,
    pub name: String,
    /// The name in the active locale.
    pub label: String,
    pub version: String,
    /// The installed version this would replace.
    pub installed: Option<String>,
    /// Every permission the plugin asks for, as `<kind>: <entry>`.
    pub permissions: Vec<String>,
    /// Permissions the installed version did not have.
    pub added_permissions: Vec<String>,
    /// `unsigned`, `selfSigned`, `trustedAuthor` or `marketplace`.
    pub trust: String,
    /// What a pack brings; `None` for other plugins.
    pub pack: Option<packs::PackReview>,
}

/// Disabling a plugin also disables these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImpactReport {
    pub required_by: Vec<PluginId>,
    pub optional_for: Vec<PluginId>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdParams {
    id: PluginId,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnableParams {
    id: PluginId,
    enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TokenParams {
    token: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallParams {
    token: String,
    /// Optional pack members to leave out.
    #[serde(default)]
    skip: Vec<PluginId>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ListParams {
    query: String,
}

pub struct Plugins {
    registry: Arc<PluginRegistry>,
    extensions: Arc<ExtensionRegistry>,
    scope: Arc<Scope>,
    manager: OnceLock<Arc<PluginManager>>,
    /// Where the user's plugins are installed.
    user: OnceLock<PluginDirs>,
    shell: OnceLock<Arc<dyn Shell>>,
    /// Where plugins' language servers go.
    language_servers: OnceLock<Arc<LanguageServers>>,
    libraries: OnceLock<Arc<Libraries>>,
    /// Where plugins with the `ai = ["complete"]` permission fill in code.
    ai_edits: OnceLock<Arc<crate::ai_edit::Edits>>,
    ai_meaning: OnceLock<Arc<crate::ai_meaning::Meaning>>,
    /// Whose tools plugins with the `ai = ["tools"]` permission offer agents outside the IDE.
    ai_agents: OnceLock<Arc<crate::ai_agent::Agents>>,
    debug_adapters: OnceLock<Arc<DebugAdapters>>,
    /// The resources plugins download when they need them.
    resources: OnceLock<Arc<PluginResources>>,
    /// Where process plugins call back into the IDE.
    backend_host: OnceLock<Arc<dyn HostHandler>>,
    /// Under which each process plugin gets its own data folder (`<root>/<plugin id>`).
    data_root: OnceLock<PathBuf>,
    cache_root: OnceLock<PathBuf>,
    targets: Targets,
    /// Plugins whose contributions are applied, with the version and folder they came from.
    contributed: Mutex<BTreeMap<PluginId, (Version, PathBuf)>>,
    /// Plugins whose contributions could not be applied, and why.
    failures: Mutex<BTreeMap<PluginId, Error>>,
    staged: Mutex<BTreeMap<String, StagedPlugin>>,
    /// The members a staged pack brings, staged with it, by the pack's token.
    staged_members: Mutex<BTreeMap<String, packs::StagedMembers>>,
    /// Folders of package files plugins and packs can be installed from (see `plugin_packs.rs`).
    catalog: OnceLock<Vec<PathBuf>>,
    next_token: AtomicU64,
    /// One change at a time.
    changing: Mutex<()>,
    listeners: Listeners,
}

impl std::fmt::Debug for Plugins {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Plugins")
            .field("registry", &self.registry)
            .field("contributed", &lock(&self.contributed).len())
            .finish_non_exhaustive()
    }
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

/// A manifest's permissions as `<kind>: <entry>` lines.
fn permission_lines(permissions: &Permissions) -> Vec<String> {
    let mut lines = Vec::new();
    for (kind, entries) in [
        ("fs", &permissions.fs),
        ("process", &permissions.process),
        ("network", &permissions.network),
        ("workspace", &permissions.workspace),
        ("ui", &permissions.ui),
        ("secrets", &permissions.secrets),
        ("accounts", &permissions.accounts),
        ("ai", &permissions.ai),
    ] {
        lines.extend(entries.iter().map(|entry| format!("{kind}: {entry}")));
    }
    lines
}

fn trust_name(level: TrustLevel) -> &'static str {
    match level {
        TrustLevel::Unsigned => "unsigned",
        TrustLevel::SelfSigned => "selfSigned",
        TrustLevel::TrustedAuthor => "trustedAuthor",
        TrustLevel::Marketplace => "marketplace",
    }
}

fn move_dir(from: &Path, to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| io_error(parent, &e))?;
    }
    fs::rename(from, to).map_err(|e| io_error(from, &e))
}

/// Finishing changes at the next start is not wired into the shell yet.
fn needs_restart(id: &PluginId, reasons: Vec<Error>) -> Error {
    let error = Error::new("plugin.change.needs-restart").with("plugin", id.as_str());
    reasons.into_iter().fold(error, Error::caused_by)
}

/// An update's folders: the live one moves aside to `kept` (when the user's copy is kept for a
/// rollback) and the staged one takes its place.
struct UpdateFolders<'a> {
    dirs: &'a PluginDirs,
    id: &'a PluginId,
    staged: &'a Path,
    live: &'a Path,
    kept: Option<PathBuf>,
}

impl UpdateFiles for UpdateFolders<'_> {
    fn apply(&mut self) -> Result<()> {
        if let Some(kept) = &self.kept {
            for previous in self.dirs.rollbacks(self.id) {
                let _ = fs::remove_dir_all(previous);
            }
            move_dir(self.live, kept)?;
        }
        move_dir(self.staged, self.live).inspect_err(|_| {
            if let Some(kept) = &self.kept {
                let _ = move_dir(kept, self.live);
            }
        })
    }

    fn undo(&mut self) {
        let _ = fs::remove_dir_all(self.live);
        if let Some(kept) = &self.kept {
            let _ = move_dir(kept, self.live);
        }
    }
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("plugin.files.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

impl Plugins {
    pub fn new(targets: Targets) -> Self {
        Self {
            registry: Arc::new(PluginRegistry::new(
                MessageBus::new("plugins"),
                environment(),
            )),
            extensions: Arc::new(ExtensionRegistry::new()),
            scope: Scope::root("plugins"),
            manager: OnceLock::new(),
            user: OnceLock::new(),
            shell: OnceLock::new(),
            language_servers: OnceLock::new(),
            libraries: OnceLock::new(),
            ai_edits: OnceLock::new(),
            ai_meaning: OnceLock::new(),
            ai_agents: OnceLock::new(),
            debug_adapters: OnceLock::new(),
            resources: OnceLock::new(),
            backend_host: OnceLock::new(),
            data_root: OnceLock::new(),
            cache_root: OnceLock::new(),
            targets,
            contributed: Mutex::new(BTreeMap::new()),
            failures: Mutex::new(BTreeMap::new()),
            staged: Mutex::new(BTreeMap::new()),
            staged_members: Mutex::new(BTreeMap::new()),
            catalog: OnceLock::new(),
            next_token: AtomicU64::new(1),
            changing: Mutex::new(()),
            listeners: Listeners::default(),
        }
    }

    /// Where process plugins call back into the IDE; set before [`Self::load`].
    pub fn set_backend_host(&self, host: Arc<dyn HostHandler>) {
        let _ = self.backend_host.set(host);
    }

    /// Where process plugins keep their own data, each in `<root>/<plugin id>` (handed to them
    /// as `DEVFORGE_PLUGIN_DATA`); set before [`Self::load`].
    pub fn set_data_root(&self, root: PathBuf) {
        let _ = self.data_root.set(root);
    }

    /// For a run that does one thing and ends (see [`PluginManager::set_brief`]).
    pub fn set_brief(&self) {
        if let Some(manager) = self.manager.get() {
            manager.set_brief();
        }
    }

    /// Where process plugins keep what they can make again, each in `<root>/<plugin id>`
    /// (handed to them as `DEVFORGE_PLUGIN_CACHE`); set before [`Self::load`].
    pub fn set_cache_root(&self, root: PathBuf) {
        let _ = self.cache_root.set(root);
    }

    /// Plugin `id`'s own data folder, when plugins have one.
    pub fn data_dir(&self, id: &PluginId) -> Option<PathBuf> {
        self.data_root.get().map(|root| root.join(id.as_str()))
    }

    /// The shell, for picking packages to install.
    pub fn set_shell(&self, shell: Arc<dyn Shell>) {
        let _ = self.shell.set(shell);
    }

    /// Shows a project of another computer for a plugin that knows how to reach it.
    pub fn show_remote(&self, params: Value) -> Result<Value> {
        #[derive(Deserialize)]
        struct Args {
            reach: crate::remote::Reach,
            path: String,
        }
        let Args { reach, path } = crate::sessions::from_value(params)?;
        let shell = self.shell.get();
        let shell = shell.ok_or_else(|| Error::new("remote.unavailable"))?;
        shell.show_remote(&reach, &path)?;
        Ok(Value::Null)
    }

    /// The resources plugins download when they need them; set once.
    pub fn set_resources(&self, resources: Arc<PluginResources>) {
        let _ = self.resources.set(resources);
    }

    /// The user's accounts, as the plugins providing them keep them.
    pub fn accounts(&self) -> &Arc<Accounts> {
        &self.targets.accounts
    }

    pub fn resources(&self) -> Option<&Arc<PluginResources>> {
        self.resources.get()
    }

    pub fn language_servers(&self) -> Option<&Arc<LanguageServers>> {
        self.language_servers.get()
    }

    pub fn ai_edits(&self) -> Option<&Arc<crate::ai_edit::Edits>> {
        self.ai_edits.get()
    }

    pub fn ai_agents(&self) -> Option<&Arc<crate::ai_agent::Agents>> {
        self.ai_agents.get()
    }

    /// Whose tools plugins offer agents outside the IDE; set once.
    pub fn set_ai_agents(&self, agents: Arc<crate::ai_agent::Agents>) {
        let _ = self.ai_agents.set(agents);
    }

    /// Where plugins fill in code with the user's completion model; set once.
    pub fn ai_meaning(&self) -> Option<&Arc<crate::ai_meaning::Meaning>> {
        self.ai_meaning.get()
    }

    pub fn set_ai_meaning(&self, meaning: Arc<crate::ai_meaning::Meaning>) {
        let _ = self.ai_meaning.set(meaning);
    }

    pub fn set_ai_edits(&self, edits: Arc<crate::ai_edit::Edits>) {
        let _ = self.ai_edits.set(edits);
    }

    /// Where plugins' language servers go; set once.
    pub fn set_language_servers(&self, servers: Arc<LanguageServers>) {
        let _ = self.language_servers.set(servers);
    }

    /// Where what plugins say of projects' libraries goes; set once.
    pub fn set_libraries(&self, libraries: Arc<Libraries>) {
        let _ = self.libraries.set(libraries);
    }

    /// Where plugins' debug adapters go; set once.
    pub fn set_debug_adapters(&self, adapters: Arc<DebugAdapters>) {
        let _ = self.debug_adapters.set(adapters);
    }

    /// The runtimes plugin code runs on.
    fn runtimes(&self) -> RuntimeLoaders {
        let host = self
            .backend_host
            .get()
            .cloned()
            .unwrap_or_else(|| Arc::new(NoHost));
        let mut process = ProcessLoader::new(host);
        if let Some(root) = self.data_root.get() {
            process = process.with_data_root(root.clone());
        }
        if let Some(root) = self.cache_root.get() {
            process = process.with_cache_root(root.clone());
        }
        RuntimeLoaders::new().with(Runtime::Process, Arc::new(process))
    }

    pub fn registry(&self) -> &Arc<PluginRegistry> {
        &self.registry
    }

    fn manager(&self) -> Result<&Arc<PluginManager>> {
        self.manager
            .get()
            .ok_or_else(|| Error::new("plugins.not-loaded"))
    }

    fn user_dirs(&self) -> Result<&PluginDirs> {
        self.user
            .get()
            .ok_or_else(|| Error::new("plugins.no-user-folder"))
    }

    /// Registers the plugins under each root (earlier roots win over later ones for the same
    /// plugin), resolves them and applies the contributions of those that resolve. Returns what
    /// could not be loaded; nothing here stops the others.
    pub fn load(&self, roots: &[(PluginDirs, Origin)], disabled: &DisabledList) -> Vec<Error> {
        let mut problems = Vec::new();
        let mut found: Vec<(devforge_plugin_manager::InstalledPlugin, Origin)> = Vec::new();
        for (dirs, origin) in roots {
            if *origin == Origin::User {
                let _ = self.user.set(dirs.clone());
            }
            let installed = match scan_installed(dirs) {
                Ok(installed) => installed,
                Err(error) => {
                    problems.push(error);
                    continue;
                }
            };
            problems.extend(installed.problems);
            for plugin in installed.plugins {
                // The newest copy; of equal ones that of the first folder.
                let id = plugin.manifest.id();
                match found.iter_mut().find(|(p, _)| p.manifest.id() == id) {
                    None => found.push((plugin, *origin)),
                    Some(kept) => {
                        if plugin.manifest.plugin.version > kept.0.manifest.plugin.version {
                            *kept = (plugin, *origin);
                        }
                    }
                }
            }
        }
        for (plugin, origin) in found {
            let id = plugin.manifest.id().clone();
            let off = disabled.is_disabled(&id) || disabled.is_quarantined(&id);
            if let Err(error) = self.registry.register(
                plugin.manifest,
                plugin.location,
                origin,
                BTreeSet::from([InstallReason::Explicit]),
                off,
            ) {
                problems.push(error);
            }
        }
        let manager = Arc::new(
            PluginManager::new(
                Arc::clone(&self.registry),
                Arc::clone(&self.extensions),
                Arc::new(self.runtimes()),
                Arc::clone(&self.scope),
            )
            .with_disabled_list(disabled.clone()),
        );
        manager.sync();
        let _ = self.manager.set(manager);
        problems.extend(self.reconcile());
        problems
    }

    /// Brings contributions in line with the plugins' states: withdraws those of plugins that
    /// stopped contributing or changed, applies those of plugins that started. Returns the
    /// contributions that failed.
    pub fn reconcile(&self) -> Vec<Error> {
        let records: BTreeMap<PluginId, PluginRecord> = self
            .registry
            .list()
            .into_iter()
            .map(|record| (record.id().clone(), record))
            .collect();
        let mut problems = Vec::new();
        {
            let mut contributed = lock(&self.contributed);
            let stale: Vec<PluginId> = contributed
                .iter()
                .filter(|(id, (version, location))| {
                    !records.get(*id).is_some_and(|record| {
                        record.state.contributes()
                            && &record.manifest.plugin.version == version
                            && &record.location == location
                    })
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in stale {
                self.withdraw(&id);
                contributed.remove(&id);
            }
            let mut failures = lock(&self.failures);
            failures.retain(|id, _| records.contains_key(id));
            for (id, record) in &records {
                if !record.state.contributes() || contributed.contains_key(id) {
                    continue;
                }
                match self.contribute(record) {
                    Ok(()) => {
                        contributed.insert(
                            id.clone(),
                            (
                                record.manifest.plugin.version.clone(),
                                record.location.clone(),
                            ),
                        );
                        failures.remove(id);
                    }
                    Err(error) => {
                        // Half a plugin is worse than none.
                        self.withdraw(id);
                        failures.insert(id.clone(), error.clone());
                        problems.push(error);
                    }
                }
            }
        }
        self.listeners.notify(CHANGED, Value::Null);
        problems
    }

    /// Calls `observer` after plugins changed.
    pub fn observe(&self, observer: impl Fn() + Send + Sync + 'static) {
        self.listeners.observe(observer);
    }

    /// Plugin `id`'s running code, started first if it is not running; only for plugins whose
    /// contributions are live.
    fn running(&self, id: &PluginId) -> Result<Arc<dyn PluginInstance>> {
        if !lock(&self.contributed).contains_key(id) {
            return Err(Error::new("plugin.not-found").with("plugin", id.as_str()));
        }
        let manager = self.manager()?;
        manager.activate(id)?;
        manager
            .instance(id)
            .ok_or_else(|| Error::new("plugin.not-running").with("plugin", id.as_str()))
    }

    /// Calls `method` of the code `implementation` plugin `id` contributes to a point of the
    /// platform, starting the plugin first if it is not running.
    pub fn call_code(
        &self,
        id: &PluginId,
        implementation: &str,
        method: &str,
        args: &Value,
    ) -> Result<Value> {
        self.running(id)?
            .call_extension(implementation, method, args)
    }

    /// [`Self::call_code`] for a call that may take up to `timeout`.
    pub fn call_code_within(
        &self,
        id: &PluginId,
        implementation: &str,
        method: &str,
        args: &Value,
        timeout: std::time::Duration,
    ) -> Result<Value> {
        self.running(id)?
            .call_extension_within(implementation, method, args, timeout)
    }

    /// A call from plugin `id`'s own UI module to the plugin's code. `caller` is
    /// `{window, project?}`.
    pub fn ui_request(
        &self,
        id: &PluginId,
        caller: &Value,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        self.running(id)?.handle_ui_request(caller, method, params)
    }

    /// One page of plugin `id`'s own view data `provider`.
    pub fn view_page(
        &self,
        id: &PluginId,
        caller: &Value,
        provider: &str,
        request: &Value,
    ) -> Result<Value> {
        self.running(id)?
            .handle_view_page(caller, provider, request)
    }

    /// Hands an event of the IDE to every plugin whose code runs.
    pub fn broadcast(&self, topic: &str, event: &Value) {
        let Ok(manager) = self.manager() else {
            return;
        };
        for id in manager.running_ids() {
            if let Some(instance) = manager.instance(&id)
                && let Err(error) = instance.handle_event(topic, event)
            {
                tracing::warn!(plugin = %id, %error, topic, "a plugin missed an event");
            }
        }
    }

    /// Window `window` shows the project at `root`: the plugins waiting for one of its files
    /// (`workspaceContains:<glob>`) start, then every running plugin gets
    /// [`PROJECT_OPENED`] (`{window, project}`). Reads the project's folders: call it off the
    /// thread that answers the window.
    pub fn project_opened(&self, window: &str, root: &Path) {
        if let Ok(manager) = self.manager() {
            let wanted = crate::project_scan::matching(root, &manager.workspace_patterns());
            for id in wanted {
                if let Err(error) = self.running(&id) {
                    tracing::warn!(plugin = %id, %error, "a plugin did not start for a project");
                }
            }
        }
        self.broadcast(
            PROJECT_OPENED,
            &serde_json::json!({ "window": window, "project": root.display().to_string() }),
        );
    }

    /// Hands an event of the IDE to plugin `id`'s code, if it runs.
    pub fn send_event(&self, id: &PluginId, topic: &str, event: &Value) {
        let Ok(manager) = self.manager() else {
            return;
        };
        if let Some(instance) = manager.instance(id)
            && let Err(error) = instance.handle_event(topic, event)
        {
            tracing::warn!(plugin = %id, %error, topic, "a plugin missed an event");
        }
    }

    /// The plugins whose code runs now.
    pub fn running_plugins(&self) -> Vec<PluginId> {
        self.manager()
            .map(|manager| manager.running_ids().into_iter().collect())
            .unwrap_or_default()
    }

    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    /// Every registered plugin whose id or version contains `query`, ordered by id.
    pub fn list(&self, query: &str) -> Vec<PluginSummary> {
        let query = query.trim().to_lowercase();
        let failures = lock(&self.failures);
        let user = self.user.get();
        self.registry
            .list()
            .into_iter()
            .map(|record| {
                let label = self.label(record.id(), &record.location, &record.manifest.plugin.name);
                (record, label)
            })
            .filter(|(record, label)| {
                query.is_empty()
                    || record.id().as_str().to_lowercase().contains(&query)
                    || label.to_lowercase().contains(&query)
                    || record.manifest.plugin.version.to_string().contains(&query)
            })
            .map(|(record, label)| {
                let id = record.id().clone();
                PluginSummary {
                    name: record.manifest.plugin.name.clone(),
                    label,
                    version: record.manifest.plugin.version.to_string(),
                    state: record.state,
                    origin: record.origin,
                    problem: record
                        .problem
                        .as_ref()
                        .or_else(|| failures.get(&id))
                        .cloned(),
                    removable: record.origin == Origin::User,
                    rollback: user
                        .and_then(|dirs| kept_version(dirs, &id))
                        .map(|kept| kept.manifest.plugin.version.to_string()),
                    settings: self.settings_place(&record),
                    offers: record.manifest.extensions.keys().cloned().collect(),
                    id,
                }
            })
            .collect()
    }

    fn settings_place(&self, record: &PluginRecord) -> Option<SettingsPlace> {
        let (id, manifest) = (record.id(), &record.manifest);
        let declared = manifest.settings.as_ref()?.page.as_ref();
        let page = settings_page(id, &manifest.plugin.name, declared).ok()?;
        Some(SettingsPlace {
            page: page.parent?,
            group: page.group?,
            label: self.label(id, &record.location, &page.title),
        })
    }

    /// `key` of `plugin` in the active locale: from its registered messages (with what
    /// language packs add), else from the locales in `location`, else the key itself.
    /// Disabled and staged plugins have no registered messages, so their own files answer.
    /// The name of installed plugin `plugin` in the active locale; its id when unknown.
    pub(crate) fn label_of(&self, plugin: &PluginId) -> String {
        match self.registry.get(plugin) {
            Some(record) => self.label(plugin, &record.location, &record.manifest.plugin.name),
            None => plugin.to_string(),
        }
    }

    pub(crate) fn label(&self, plugin: &PluginId, location: &Path, key: &str) -> String {
        let locale = self.targets.translations.state().locale;
        if let Some(text) = self
            .targets
            .translations
            .bundle(plugin, &locale)
            .messages
            .get(key)
        {
            return text.clone();
        }
        packs::text(&packs::folder_messages(location), &locale, key)
    }

    /// What disabling `id` also disables.
    pub fn disable_impact(&self, id: &PluginId) -> Result<ImpactReport> {
        let impact = self.manager()?.disable_impact(id)?;
        Ok(ImpactReport {
            required_by: impact.required_by.into_iter().collect(),
            optional_for: impact.optional_for.into_iter().collect(),
        })
    }

    pub fn set_enabled(&self, id: &PluginId, enabled: bool) -> Result<ChangeReport> {
        let _changing = lock(&self.changing);
        let manager = self.manager()?;
        let outcome = if enabled {
            manager.enable(id)?
        } else {
            manager.disable(id)?
        };
        self.reconcile();
        Ok(ChangeReport::of(outcome))
    }

    /// Replaces what the license grants: plugins it no longer covers stop, newly covered ones
    /// start.
    pub fn apply_entitlements(
        &self,
        provider: Arc<dyn EntitlementProvider>,
    ) -> Result<ChangeReport> {
        let _changing = lock(&self.changing);
        let outcome = self.manager()?.apply_entitlements(provider);
        self.reconcile();
        Ok(ChangeReport::of(outcome))
    }

    /// Removes a plugin the user installed, files included.
    pub fn uninstall(&self, id: &PluginId) -> Result<ChangeReport> {
        let _changing = lock(&self.changing);
        let record = self
            .registry
            .get(id)
            .ok_or_else(|| Error::new("plugin.not-found").with("plugin", id.as_str()))?;
        if record.origin != Origin::User {
            return Err(Error::new("plugin.uninstall.bundled").with("plugin", id.as_str()));
        }
        let outcome = self.manager()?.uninstall(id)?;
        if matches!(outcome, ChangeOutcome::Applied { .. }) {
            // Out of the way at once, deleted after; a leftover in the trash is cleaned later.
            if let Ok(dirs) = self.user_dirs() {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis());
                let trash = dirs.trash().join(format!("{id}-{stamp}"));
                if move_dir(&record.location, &trash).is_ok() {
                    let _ = fs::remove_dir_all(&trash);
                }
            }
            if let Some(resources) = self.resources.get() {
                resources.plugin_removed(id);
            }
        }
        self.reconcile();
        Ok(ChangeReport::of(outcome))
    }

    /// Returns `id` to the version its last update replaced.
    pub fn rollback(&self, id: &PluginId) -> Result<ChangeReport> {
        let _changing = lock(&self.changing);
        let dirs = self.user_dirs()?;
        let journal = Journal::new(dirs.journal());
        let outcome = self.manager()?.rollback(dirs, &journal, id)?;
        self.reconcile();
        Ok(ChangeReport::of(outcome))
    }

    /// Unpacks and checks the package at `path`, keeping it staged until the user decides.
    pub fn inspect(&self, path: &Path) -> Result<PackageInfo> {
        self.inspect_from(path, false)
    }

    /// [`inspect`](Self::inspect) of a package a plugin repository vouched for (`vouched`): what
    /// it signed is as good as a signature in the package.
    pub(crate) fn inspect_from(&self, path: &Path, vouched: bool) -> Result<PackageInfo> {
        let (staged, level) = self.stage_checked(path)?;
        let token = format!("pkg-{}", self.next_token.fetch_add(1, Ordering::Relaxed));
        let pack = if staged.manifest.is_pack() || !self.needs(&staged.manifest).is_empty() {
            match self.review_pack(&staged) {
                Ok((review, members)) => {
                    let absent = review
                        .members
                        .iter()
                        .filter(|m| m.optional && !m.state.can_install())
                        .map(|m| m.id.clone())
                        .collect();
                    lock(&self.staged_members)
                        .insert(token.clone(), packs::StagedMembers { members, absent });
                    Some(review)
                }
                Err(error) => {
                    let _ = self.discard_staged(&staged);
                    return Err(error);
                }
            }
        } else {
            None
        };
        let manifest = &staged.manifest;
        let installed = self.registry.get(manifest.id());
        let added = installed
            .as_ref()
            .map(|old| {
                permission_lines(&added_permissions(
                    &old.manifest.permissions,
                    &manifest.permissions,
                ))
            })
            .unwrap_or_else(|| permission_lines(&manifest.permissions));
        let info = PackageInfo {
            token: token.clone(),
            id: manifest.id().clone(),
            name: manifest.plugin.name.clone(),
            label: self.label(manifest.id(), &staged.dir, &manifest.plugin.name),
            version: manifest.plugin.version.to_string(),
            installed: installed.map(|old| old.manifest.plugin.version.to_string()),
            permissions: permission_lines(&manifest.permissions),
            added_permissions: added,
            trust: match level {
                TrustLevel::Unsigned | TrustLevel::SelfSigned if vouched => "marketplace",
                level => trust_name(level),
            }
            .to_string(),
            pack,
        };
        lock(&self.staged).insert(token, staged);
        Ok(info)
    }

    /// Lets the user choose a package and checks it; `None` if they cancel.
    pub fn pick_package(&self) -> Result<Option<PackageInfo>> {
        let shell = self
            .shell
            .get()
            .ok_or_else(|| Error::new("plugins.no-shell"))?;
        match shell.pick_file(None) {
            Some(path) => self.inspect(&path).map(Some),
            None => Ok(None),
        }
    }

    /// Throws a staged package away.
    pub fn discard(&self, token: &str) -> Result<()> {
        let members = lock(&self.staged_members).remove(token).unwrap_or_default();
        for member in &members.members {
            self.discard_staged(member)?;
        }
        let staged = lock(&self.staged).remove(token);
        if let Some(staged) = staged {
            self.discard_staged(&staged)?;
        }
        Ok(())
    }

    /// Unpacks the package at `path` and checks its signatures.
    fn stage_checked(&self, path: &Path) -> Result<(StagedPlugin, TrustLevel)> {
        let dirs = self.user_dirs()?;
        let staging = Staging::new(dirs.staging());
        let staged = staging.stage(path, &Target::current(environment()))?;
        match verify_package(
            &staged.digests,
            staged.author_signature.as_deref(),
            staged.marketplace_signature.as_deref(),
            &TrustStore::new(),
        ) {
            Ok(verified) => Ok((staged, verified.level)),
            Err(error) => {
                let _ = staging.discard(&staged);
                Err(error)
            }
        }
    }

    fn discard_staged(&self, staged: &StagedPlugin) -> Result<()> {
        Staging::new(self.user_dirs()?.staging()).discard(staged)
    }

    /// Installs a staged package: a new plugin, or an update of an installed one whose previous
    /// version is kept for a rollback.
    /// Optional members of a pack in `skip` are left out.
    pub fn install(&self, token: &str, skip: &BTreeSet<PluginId>) -> Result<ChangeReport> {
        let _changing = lock(&self.changing);
        let staged = lock(&self.staged)
            .remove(token)
            .ok_or_else(|| Error::new("plugin.package.unknown").with("token", token))?;
        if staged.manifest.is_pack() {
            let members = lock(&self.staged_members).remove(token).unwrap_or_default();
            let skip = skip.union(&members.absent).cloned().collect();
            return self.install_pack(staged, members.members, &skip);
        }
        let needed = lock(&self.staged_members).remove(token).unwrap_or_default();
        let needed = match self.install_needed(staged.manifest.id(), needed.members) {
            Ok(needed) => needed,
            Err(error) => {
                let _ = self.discard_staged(&staged);
                return Err(error);
            }
        };
        let installed = self.install_staged(staged);
        if installed.is_err() {
            self.remove_needed(&needed);
            self.reconcile();
        }
        installed
    }

    /// Installs a staged plugin, or updates the installed one to it.
    fn install_staged(&self, staged: StagedPlugin) -> Result<ChangeReport> {
        let dirs = self.user_dirs()?.clone();
        let manifest = staged.manifest.clone();
        let id = manifest.id().clone();
        let live = dirs.live(&id);
        let existing = self.registry.get(&id);
        let outcome = match &existing {
            Some(old) => {
                // The user's copy of an updated plugin moves aside, to be rolled back to, once
                // the old version has stopped: some systems move no folder whose program runs.
                let kept = (old.origin == Origin::User && live.exists())
                    .then(|| dirs.rollback_of(&id, &old.manifest.plugin.version));
                let mut files = UpdateFolders {
                    dirs: &dirs,
                    id: &id,
                    staged: &staged.dir,
                    live: &live,
                    kept,
                };
                let outcome = self
                    .manager()?
                    .update_with(manifest, live.clone(), &mut files);
                // A staged copy that did not move into place is no longer wanted.
                if staged.dir.exists() {
                    let _ = self.discard_staged(&staged);
                }
                match outcome? {
                    ChangeOutcome::RestartRequired { reasons } => {
                        return Err(needs_restart(&id, reasons));
                    }
                    outcome => outcome,
                }
            }
            None => {
                let undo = |error: Error| -> Error {
                    let _ = fs::remove_dir_all(&live);
                    error
                };
                move_dir(&staged.dir, &live)?;
                match self.manager()?.install(
                    manifest,
                    live.clone(),
                    Origin::User,
                    BTreeSet::from([InstallReason::Explicit]),
                ) {
                    Ok(ChangeOutcome::RestartRequired { reasons }) => {
                        return Err(undo(needs_restart(&id, reasons)));
                    }
                    Ok(outcome) => outcome,
                    Err(error) => return Err(undo(error)),
                }
            }
        };
        self.reconcile();
        Ok(ChangeReport::of(outcome))
    }

    /// Applies what `record` declares.
    fn contribute(&self, record: &PluginRecord) -> Result<()> {
        let manifest = &record.manifest;
        let id = manifest.id().clone();
        if manifest.is_language_pack() {
            // Its own texts (its name, in English and in the languages it ships) first.
            let (source, locales) = read_locales(&id, &record.location)?;
            self.targets.translations.add_plugin(
                id.clone(),
                manifest.plugin.version.clone(),
                source,
                locales,
            );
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
        // What New in the project view makes: changed on the plugin's own page, which one
        // without settings has for this.
        let templates: Vec<_> = extensions(manifest, crate::file_templates::FILE_TEMPLATE_POINT)
            .map(|payload| crate::file_templates::template_def(manifest, payload))
            .collect::<Result<_>>()?;
        let templates =
            (!templates.is_empty()).then(|| crate::file_templates::TemplateSet::of(&id, templates));
        let mut declared = match &manifest.settings {
            Some(decl) => Some((
                settings_page(&id, &manifest.plugin.name, decl.page.as_ref())?,
                settings_schema(manifest, &record.location, decl)?,
            )),
            None => None,
        };
        if let Some(set) = &templates {
            let (_, schema) = match &mut declared {
                Some(declared) => declared,
                none => none.insert((
                    settings_page(&id, &manifest.plugin.name, None)?,
                    serde_json::json!({ "type": "object", "properties": {} }),
                )),
            };
            schema["properties"][crate::file_templates::KEY] = set.property();
        }
        if let Some((page, schema)) = &declared {
            self.targets.settings.add_page(
                &id,
                &page.id,
                &page.title,
                page.parent.as_deref(),
                &page.section,
                schema,
            )?;
            if let Some(group) = &page.group {
                self.targets.settings.group_page(&page.id, group);
            }
        }
        for action in &manifest.actions {
            self.targets.menus.add_action(action_def(&id, action)?);
        }
        for payload in extensions(manifest, ACTION_GROUP_POINT) {
            self.targets.menus.add_group(group_def(&id, payload)?);
        }
        if let (Some(set), Some((page, _))) = (templates, &declared) {
            let key = format!("{}.{}", page.section, crate::file_templates::KEY);
            let value = self.targets.settings.settings().get(&key);
            self.targets.file_templates.add(
                key,
                set,
                &value.unwrap_or_default(),
                &self.targets.menus,
            )?;
        }
        for payload in extensions(manifest, crate::ai_providers::AI_PROVIDER_POINT) {
            self.targets
                .ai
                .add(crate::ai_providers::provider_def(manifest, payload)?);
        }
        for payload in extensions(manifest, crate::ai_plugin_tools::AI_TOOL_POINT) {
            self.targets
                .ai_tools
                .add(crate::ai_plugin_tools::tool_def(manifest, payload)?);
        }
        for payload in extensions(manifest, crate::ai_background::AI_BACKGROUND_POINT) {
            self.targets
                .ai_background
                .add(crate::ai_background::background_def(manifest, payload)?);
        }
        for payload in extensions(manifest, crate::ai_agent::AI_APPROVAL_POINT) {
            self.targets
                .ai_approvals
                .add(crate::ai_agent::policy_def(manifest, payload)?);
        }
        for payload in extensions(manifest, crate::ai_context::AI_CONTEXT_POINT) {
            self.targets
                .ai_context
                .add(crate::ai_context::provider_def(manifest, payload)?);
        }
        for payload in extensions(manifest, crate::onboarding::ONBOARDING_POINT) {
            self.targets
                .onboarding_steps
                .add(crate::onboarding::step_def(manifest, payload)?);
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
        for payload in extensions(manifest, PROJECT_IMPORTER_POINT) {
            self.targets.workspaces.add(importer_def(&id, payload)?);
        }
        if let Some(libraries) = self.libraries.get() {
            for payload in extensions(manifest, PROJECT_LIBRARIES_POINT) {
                libraries.add(libraries_def(&id, payload)?);
            }
        }
        if let Some(servers) = self.language_servers.get() {
            for payload in extensions(manifest, LANGUAGE_SERVER_POINT) {
                servers.add(server_def(manifest, &record.location, payload)?);
            }
            for payload in extensions(manifest, CAPABILITY_ROUTE_POINT) {
                servers.add_route(route_def(manifest, payload)?);
            }
            for payload in extensions(manifest, SERVICE_POINT) {
                servers.add_service(service_def(manifest, payload)?);
            }
        }
        for payload in extensions(manifest, RUN_CONFIGURATION_TYPE_POINT) {
            self.targets.run_types.add(type_def(manifest, payload)?);
        }
        for payload in extensions(manifest, BUILD_SYSTEM_POINT) {
            let system = build_system(&id, payload)?;
            self.targets.run_types.add_build_system(system);
        }
        for payload in extensions(manifest, EXECUTION_TARGET_POINT) {
            if let Some(target) = target_type(manifest, payload)? {
                self.targets.run_types.add_target_type(target);
            }
        }
        for payload in extensions(manifest, COVERAGE_POINT) {
            self.targets.run_types.add_measurer(measurer(&id, payload)?);
        }
        for payload in extensions(manifest, PROJECT_GENERATOR_POINT) {
            self.targets
                .new_projects
                .add(generator_def(manifest, payload)?);
        }
        if let Some(adapters) = self.debug_adapters.get() {
            for payload in extensions(manifest, DEBUG_ADAPTER_POINT) {
                adapters.add(adapter_def(manifest, &record.location, payload)?);
            }
        }
        for payload in extensions(manifest, LANGUAGE_POINT) {
            self.targets.languages.add(language_def(&id, payload)?);
        }
        for payload in extensions(manifest, FILE_INDEX_POINT) {
            self.targets.indexes.add(index_def(&id, payload)?)?;
        }
        for payload in extensions(manifest, STUB_INDEX_POINT) {
            self.targets.indexes.add_stub(&id, payload)?;
        }
        for payload in extensions(manifest, GOTO_SYMBOL_POINT) {
            self.targets.symbols.add(symbol_source(&id, payload)?);
        }
        for payload in extensions(manifest, FILE_SYSTEM_POINT) {
            self.targets.file_systems.add(file_system(&id, payload)?)?;
        }
        for payload in extensions(manifest, STRUCTURE_POINT) {
            self.targets.structures.add(provider_def(&id, payload)?);
        }
        for payload in extensions(manifest, INJECTOR_POINT) {
            self.targets
                .structures
                .add_injector(injector_def(&id, payload)?);
        }
        for payload in extensions(manifest, ANNOTATOR_POINT) {
            self.targets.annotators.add(annotator_def(&id, payload)?);
        }
        for payload in extensions(manifest, FILE_EDITOR_POINT) {
            self.targets
                .file_editors
                .add(file_editor(manifest, payload)?);
        }
        for payload in extensions(manifest, CODE_BLOCK_POINT) {
            self.targets.code_blocks.add(code_block(manifest, payload)?);
        }
        for payload in extensions(manifest, FILE_OPERATION_POINT) {
            self.targets
                .file_operations
                .add(operation_def(&id, payload)?);
        }
        for payload in extensions(manifest, EDITOR_KEYS_POINT) {
            self.targets
                .editor_keys
                .add(editor_keys(manifest, payload)?);
        }
        for payload in extensions(manifest, TRACKER_POINT) {
            self.targets.change_trackers.add(tracker_def(&id, payload)?);
        }
        for payload in extensions(manifest, ACCOUNT_POINT) {
            self.targets.accounts.add(account_def(&id, payload)?);
        }
        for payload in extensions(manifest, MARKER_POINT) {
            self.targets.markers.add(marker_def(&id, payload)?);
        }
        for payload in extensions(manifest, CONSOLE_FILTER_POINT) {
            self.targets
                .console_filters
                .add(console_filter(&id, payload)?);
        }
        for payload in extensions(manifest, FILE_CHECKER_POINT) {
            self.targets.file_checkers.add(checker_def(&id, payload)?);
        }
        for payload in extensions(manifest, FORMATTER_POINT) {
            self.targets.formatters.add(formatter_def(&id, payload)?);
        }
        for payload in extensions(manifest, FILE_STYLE_POINT) {
            self.targets.file_styles.add(style_def(&id, payload)?);
        }
        for payload in extensions(manifest, crate::inline_completions::INLINE_COMPLETION_POINT) {
            self.targets
                .inline_completions
                .add(crate::inline_completions::provider_def(&id, payload)?);
        }
        for payload in extensions(manifest, GENERATOR_POINT) {
            self.targets
                .generators
                .add(file_provider(GENERATOR_POINT, &id, payload)?);
        }
        for payload in extensions(manifest, TEMPLATE_POINT) {
            self.targets.templates.add(template_set(&id, payload)?);
        }
        for payload in extensions(manifest, THEME_POINT) {
            self.targets
                .themes
                .add(theme_def(&id, &record.location, payload)?);
        }
        for payload in extensions(manifest, ICON_THEME_POINT) {
            self.targets
                .icon_themes
                .add(icon_theme(&id, &record.location, payload)?);
        }
        for payload in extensions(manifest, KEYMAP_POINT) {
            self.targets
                .key_schemes
                .add(key_scheme(&id, &record.location, payload)?);
        }
        for payload in extensions(manifest, STATUS_BAR_WIDGET_POINT) {
            self.targets
                .workbench
                .add_status_bar_widget(status_bar_widget(manifest, payload)?);
        }
        for payload in extensions(manifest, SETTINGS_PAGE_POINT) {
            self.targets
                .settings
                .add_module_page(&id, module_page(manifest, payload)?);
        }
        Ok(())
    }

    /// Takes back everything `plugin` contributed.
    pub fn withdraw(&self, plugin: &PluginId) {
        self.targets.translations.remove_plugin(plugin);
        self.targets.menus.remove_plugin(plugin);
        self.targets.workbench.remove_plugin(plugin);
        self.targets.grammars.remove_plugin(plugin);
        self.targets.themes.remove_plugin(plugin);
        self.targets.icon_themes.remove_plugin(plugin);
        self.targets.views.remove_plugin(plugin);
        self.targets.files.remove_plugin(plugin);
        self.targets.settings.remove_plugin(plugin);
        self.targets.structures.remove_plugin(plugin);
        self.targets.languages.remove_plugin(plugin);
        self.targets.indexes.remove_plugin(plugin);
        self.targets.symbols.remove_plugin(plugin);
        self.targets.file_systems.remove_plugin(plugin);
        self.targets
            .file_templates
            .remove_plugin(plugin, &self.targets.menus);
        self.targets.onboarding_steps.remove_plugin(plugin);
        self.targets.ai.remove_plugin(plugin);
        self.targets.ai_context.remove_plugin(plugin);
        self.targets.ai_approvals.remove_plugin(plugin);
        self.targets.ai_background.remove_plugin(plugin);
        self.targets.ai_tools.remove_plugin(plugin);
        self.targets.file_decorations.remove_plugin(plugin);
        self.targets.formatters.remove_plugin(plugin);
        self.targets.file_styles.remove_plugin(plugin);
        self.targets.file_checkers.remove_plugin(plugin);
        self.targets.inline_completions.remove_plugin(plugin);
        self.targets.annotators.remove_plugin(plugin);
        self.targets.editor_keys.remove_plugin(plugin);
        self.targets.file_editors.remove_plugin(plugin);
        self.targets.code_blocks.remove_plugin(plugin);
        self.targets.file_operations.remove_plugin(plugin);
        self.targets.key_schemes.remove_plugin(plugin);
        self.targets.change_trackers.remove_plugin(plugin);
        self.targets.accounts.remove_plugin(plugin);
        self.targets.markers.remove_plugin(plugin);
        self.targets.console_filters.remove_plugin(plugin);
        self.targets.new_projects.remove_plugin(plugin);
        self.targets.generators.remove_plugin(plugin);
        self.targets.templates.remove_plugin(plugin);
        if let Some(servers) = self.language_servers.get() {
            servers.remove_plugin(plugin);
        }
        self.targets.workspaces.remove_plugin(plugin);
        if let Some(libraries) = self.libraries.get() {
            libraries.remove_plugin(plugin);
        }
        self.targets.run_types.remove_plugin(plugin);
        if let Some(adapters) = self.debug_adapters.get() {
            adapters.remove_plugin(plugin);
        }
    }

    /// Adds the `plugins/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("plugins/list", move |params, _context| {
            let params: ListParams = if params.is_null() {
                ListParams::default()
            } else {
                from_value(params)?
            };
            to_value(&this.list(&params.query))
        })?;
        let this = Arc::clone(self);
        router.request("plugins/disableImpact", move |params, _context| {
            let params: IdParams = from_value(params)?;
            to_value(&this.disable_impact(&params.id)?)
        })?;
        let this = Arc::clone(self);
        router.request("plugins/setEnabled", move |params, _context| {
            let params: EnableParams = from_value(params)?;
            to_value(&this.set_enabled(&params.id, params.enabled)?)
        })?;
        let this = Arc::clone(self);
        router.request("plugins/uninstall", move |params, _context| {
            let params: IdParams = from_value(params)?;
            to_value(&this.uninstall(&params.id)?)
        })?;
        let this = Arc::clone(self);
        router.request("plugins/rollback", move |params, _context| {
            let params: IdParams = from_value(params)?;
            to_value(&this.rollback(&params.id)?)
        })?;
        let this = Arc::clone(self);
        router.request("plugins/pickPackage", move |_params, _context| {
            Ok(json!({ "package": this.pick_package()? }))
        })?;
        let this = Arc::clone(self);
        router.request("plugins/install", move |params, _context| {
            let params: InstallParams = from_value(params)?;
            to_value(&this.install(&params.token, &params.skip.into_iter().collect())?)
        })?;
        self.serve_catalog(router)?;
        let this = Arc::clone(self);
        router.request("plugins/discard", move |params, _context| {
            let params: TokenParams = from_value(params)?;
            this.discard(&params.token)?;
            Ok(Value::Null)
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
        icon: None,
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
    /// Lower comes first on its side's stripe.
    #[serde(default)]
    order: i32,
    /// `false` for a window few need all day: no button until the user wants one.
    #[serde(default = "crate::workbench::shown")]
    button: bool,
}

/// The permission a plugin needs to put its own components in the page.
pub const UI_MODULE_PERMISSION: &str = "ui-module";
/// The permission a plugin needs to show its own pages in a sandboxed frame.
pub const WEBVIEW_PERMISSION: &str = "webview";

/// Fails unless `file` lies under the plugin's `ui/` folder and the plugin holds `permission`
/// (`ui-module` or `webview`) to show it.
fn check_ui_file(manifest: &Manifest, point: &str, file: &str, permission: &str) -> Result<()> {
    let plugin = manifest.id();
    check_path(file).map_err(|e| invalid(plugin, point, file.to_string()).caused_by(e))?;
    if !file.starts_with("ui/") {
        return Err(invalid(plugin, point, "panel files live under ui/"));
    }
    if !manifest.permissions.ui.iter().any(|p| p == permission) {
        let refusal = if permission == WEBVIEW_PERMISSION {
            "plugin.webview.not-permitted"
        } else {
            "plugin.ui-module.not-permitted"
        };
        return Err(Error::new(refusal)
            .with("plugin", plugin.as_str())
            .with("file", file));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ModulePagePayload {
    id: String,
    title: String,
    #[serde(default)]
    parent: Option<String>,
    module: String,
    /// Whether SDKs are chosen there.
    #[serde(default)]
    sdks: bool,
}

/// A `settingsPage` extension: a page of the settings dialog the plugin draws with its UI
/// module, which needs the `ui-module` permission.
pub fn module_page(manifest: &Manifest, payload: &Value) -> Result<PageInfo> {
    let plugin = manifest.id();
    let page: ModulePagePayload = serde_json::from_value(payload.clone())
        .map_err(|e| invalid(plugin, SETTINGS_PAGE_POINT, e.to_string()))?;
    check_ui_file(
        manifest,
        SETTINGS_PAGE_POINT,
        &page.module,
        UI_MODULE_PERMISSION,
    )?;
    Ok(PageInfo {
        id: page.id,
        plugin: plugin.clone(),
        title: page.title,
        parent: page.parent,
        group: None,
        groups: Vec::new(),
        module: Some(PageModule {
            path: page.module,
            version: manifest.plugin.version.to_string(),
        }),
        sdks: page.sdks,
    })
}

/// A `fileEditor` extension.
fn file_editor(manifest: &Manifest, payload: &Value) -> Result<FileEditorDef> {
    let plugin = manifest.id();
    let payload: crate::file_editors::Payload = serde_json::from_value(payload.clone())
        .map_err(|e| invalid(plugin, FILE_EDITOR_POINT, e.to_string()))?;
    for module in std::iter::once(&payload.module).chain(&payload.text) {
        check_ui_file(manifest, FILE_EDITOR_POINT, module, UI_MODULE_PERMISSION)?;
    }
    Ok(FileEditorDef {
        plugin: plugin.clone(),
        version: manifest.plugin.version.to_string(),
        payload,
    })
}

/// A `codeBlock` extension.
fn code_block(manifest: &Manifest, payload: &Value) -> Result<CodeBlockDef> {
    let plugin = manifest.id();
    let payload: crate::code_blocks::Payload = serde_json::from_value(payload.clone())
        .map_err(|e| invalid(plugin, CODE_BLOCK_POINT, e.to_string()))?;
    check_ui_file(
        manifest,
        CODE_BLOCK_POINT,
        &payload.module,
        UI_MODULE_PERMISSION,
    )?;
    Ok(CodeBlockDef {
        plugin: plugin.clone(),
        version: manifest.plugin.version.to_string(),
        payload,
    })
}

/// An `editorKeys` extension.
fn editor_keys(manifest: &Manifest, payload: &Value) -> Result<EditorKeysDef> {
    let plugin = manifest.id();
    let payload: crate::editor_keys::Payload = serde_json::from_value(payload.clone())
        .map_err(|e| invalid(plugin, EDITOR_KEYS_POINT, e.to_string()))?;
    check_ui_file(
        manifest,
        EDITOR_KEYS_POINT,
        &payload.module,
        UI_MODULE_PERMISSION,
    )?;
    Ok(EditorKeysDef {
        plugin: plugin.clone(),
        version: manifest.plugin.version.to_string(),
        payload,
    })
}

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
    if let Some(file) = &window.module {
        check_ui_file(manifest, TOOL_WINDOW_POINT, file, UI_MODULE_PERMISSION)?;
    }
    if let Some(file) = &window.webview {
        check_ui_file(manifest, TOOL_WINDOW_POINT, file, WEBVIEW_PERMISSION)?;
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
        builtin: None,
        order: window.order,
        button: window.button,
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
    /// A UI module under the plugin's `ui/` folder; needs the `ui-module` permission.
    #[serde(default)]
    module: Option<String>,
}

/// A `statusBarWidget` extension; the id is qualified with the plugin's. A widget drawn by a
/// UI module of the plugin needs the `ui-module` permission.
pub fn status_bar_widget(manifest: &Manifest, payload: &Value) -> Result<StatusBarWidget> {
    let plugin = manifest.id();
    let widget: WidgetPayload = serde_json::from_value(payload.clone())
        .map_err(|e| invalid(plugin, STATUS_BAR_WIDGET_POINT, e.to_string()))?;
    if let Some(file) = &widget.module {
        check_ui_file(
            manifest,
            STATUS_BAR_WIDGET_POINT,
            file,
            UI_MODULE_PERMISSION,
        )?;
    }
    Ok(StatusBarWidget {
        id: format!("{plugin}.{}", widget.id),
        plugin: plugin.clone(),
        alignment: widget.alignment.unwrap_or(Alignment::Right),
        text: widget.text,
        tooltip: widget.tooltip,
        order: widget.order,
        module: widget.module,
        version: manifest.plugin.version.to_string(),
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
    /// The part of the parent that shows them, instead of a page of their own.
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    section: Option<String>,
}

/// Where a plugin's settings go.
struct SettingsPage {
    id: String,
    /// Translation key.
    title: String,
    parent: Option<String>,
    group: Option<String>,
    section: String,
}

/// Where the settings of `plugin` go. Without a page
/// table the page and section are named after the plugin (`maven` for `…devforge.maven`) and
/// the page is titled with the plugin's name.
/// The settings `decl` declares: written in the manifest, or in a schema file of the package.
fn settings_schema(manifest: &Manifest, location: &Path, decl: &SettingsDecl) -> Result<Value> {
    let id = manifest.id();
    match (manifest.inline_settings_schema(), &decl.schema) {
        (Some(schema), _) => Ok(schema),
        (None, Some(file)) => {
            check_path(file).map_err(|e| invalid(id, "settings", file.clone()).caused_by(e))?;
            let text = fs::read_to_string(location.join(file))
                .map_err(|e| invalid(id, "settings", e.to_string()))?;
            serde_json::from_str(&text).map_err(|e| invalid(id, "settings", e.to_string()))
        }
        (None, None) => Err(invalid(id, "settings", "no settings")),
    }
}

fn settings_page(plugin: &PluginId, name: &str, page: Option<&Value>) -> Result<SettingsPage> {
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
    Ok(SettingsPage {
        id: payload.id.unwrap_or_else(|| short.clone()),
        title: payload.title.unwrap_or_else(|| name.to_string()),
        parent: payload.parent,
        group: payload.group,
        section: payload.section.unwrap_or(short),
    })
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ThemePayload {
    id: String,
    label: String,
    base: crate::themes::Base,
    file: String,
}

/// A `theme` extension; its colors are read now from the plugin's directory.
pub fn theme_def(plugin: &PluginId, location: &Path, payload: &Value) -> Result<ThemeDef> {
    let theme: ThemePayload = serde_json::from_value(payload.clone())
        .map_err(|e| invalid(plugin, THEME_POINT, e.to_string()))?;
    check_path(&theme.file)
        .map_err(|e| invalid(plugin, THEME_POINT, theme.file.clone()).caused_by(e))?;
    let colors = crate::themes::read_colors(&location.join(&theme.file))
        .map_err(|e| invalid(plugin, THEME_POINT, theme.id.clone()).caused_by(e))?;
    Ok(ThemeDef {
        info: ThemeInfo {
            id: format!("{plugin}.{}", theme.id),
            plugin: plugin.clone(),
            label: theme.label,
            name: None,
            base: theme.base,
        },
        colors,
    })
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct KeySchemePayload {
    id: String,
    label: String,
    file: String,
}

/// An `iconTheme` extension; its pictures are read now from the plugin's directory.
fn icon_theme(plugin: &PluginId, location: &Path, payload: &Value) -> Result<IconThemeDef> {
    let theme: KeySchemePayload = serde_json::from_value(payload.clone())
        .map_err(|e| invalid(plugin, ICON_THEME_POINT, e.to_string()))?;
    check_path(&theme.file)
        .map_err(|e| invalid(plugin, ICON_THEME_POINT, theme.file.clone()).caused_by(e))?;
    let icons = crate::icon_themes::read(&location.join(&theme.file))
        .map_err(|e| invalid(plugin, ICON_THEME_POINT, theme.id.clone()).caused_by(e))?;
    Ok(IconThemeDef {
        info: IconThemeInfo {
            id: format!("{plugin}.{}", theme.id),
            plugin: plugin.clone(),
            label: theme.label,
        },
        icons,
    })
}

/// A `keymap` extension; its keys are read now from the plugin's directory.
fn key_scheme(plugin: &PluginId, location: &Path, payload: &Value) -> Result<SchemeDef> {
    let scheme: KeySchemePayload = serde_json::from_value(payload.clone())
        .map_err(|e| invalid(plugin, KEYMAP_POINT, e.to_string()))?;
    check_path(&scheme.file)
        .map_err(|e| invalid(plugin, KEYMAP_POINT, scheme.file.clone()).caused_by(e))?;
    let file = location.join(&scheme.file);
    let keys = crate::key_schemes::read(&file, crate::menus::key_os())
        .map_err(|e| invalid(plugin, KEYMAP_POINT, scheme.id.clone()).caused_by(e))?;
    Ok(SchemeDef {
        info: SchemeInfo {
            id: format!("{plugin}.{}", scheme.id),
            plugin: plugin.clone(),
            label: scheme.label,
        },
        keys,
    })
}

#[path = "plugin_packs.rs"]
pub mod packs;

#[path = "plugin_extensions.rs"]
pub mod extension_calls;

#[path = "plugin_services.rs"]
pub mod service_calls;

#[cfg(test)]
#[path = "plugins_test.rs"]
pub(crate) mod tests;
