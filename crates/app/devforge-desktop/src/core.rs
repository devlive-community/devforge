//! The core side of a desktop session. The core runs in this process (InProc transport);
//! its services are added to the router as the shell grows.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use devforge_base::{Error, Result};
use devforge_index::IdIndexer;
use devforge_plugin_manager::{DisabledList, Origin, PluginDirs};
use devforge_protocol::{Endpoint, Router, Session};
use devforge_store::Store;
use serde::Serialize;
use serde_json::Value;

use crate::accounts::Accounts;
use crate::annotations::Annotators;
use crate::backends::{BackendEvents, BackendProviders, Backends};
use crate::change_trackers::ChangeTrackers;
use crate::code_blocks::CodeBlocks;
use crate::console_filters::ConsoleFilters;
use crate::debugger::{DebugAdapters, Debugger};
use crate::declared_indexes::DeclaredIndexes;
use crate::decorations::Decorations;
use crate::documents::Documents;
use crate::download_consent::DownloadConsent;
use crate::downloads::Downloads;
use crate::editor_keys::EditorKeys;
use crate::executions::Executions;
use crate::file_checkers::{FileCheckers, with_params};
use crate::file_editors::FileEditors;
use crate::file_formats::ChosenEncodings;
use crate::file_operations::FileOperations;
use crate::file_styles::FileStyles;
use crate::file_systems::FileSystems;
use crate::file_types::{FileTypes, Knowledge, Known};
use crate::files::Files;
use crate::find_in_files::FindInFiles;
use crate::formatters::Formatters;
use crate::generators::Generators;
use crate::grammars::Grammars;
use crate::hot_exit::{self, HotExit};
use crate::i18n::Translations;
use crate::indexing::Indexing;
use crate::language_servers::LanguageServers;
use crate::languages::Languages;
use crate::libraries::Libraries;
use crate::licensing::Licensing;
use crate::markers::Markers;
use crate::marketplace::Marketplace;
use crate::menus::Menus;
use crate::new_projects::NewProjects;
use crate::onboarding::Onboarding;
use crate::plugin_files::PluginFiles;
use crate::plugin_network::PluginNetwork;
use crate::plugin_notices::Notices;
use crate::plugin_resources::PluginResources;
use crate::plugins::{Plugins, Targets};
use crate::projects::Projects;
use crate::quit::{Pending, QuitGuard};
use crate::refactorings::Refactorings;
use crate::run_configurations::RunTypes;
use crate::run_history::RunHistory;
use crate::search::Search;
use crate::sessions::Windows;
use crate::setting_paths::SettingPaths;
use crate::settings::SettingsService;
use crate::settings_sync::SettingsSync;
use crate::shared_indexes::SHARED_URL_KEY;
use crate::structure::Structures;
use crate::symbols::SymbolSources;
use crate::tasks::{self, Tasks};
use crate::telemetry::Telemetry;
use crate::templates::Templates;
use crate::themes::Themes;
use crate::updater::{Source, Updater};
use crate::views::Views;
use crate::workbench::{Anchor, ToolWindow, Workbench};
use devforge_download::DownloadRequest;

/// How long saving or opening a file waits for a plugin to say how it is written.
const STYLE_LIMIT: std::time::Duration = std::time::Duration::from_secs(2);

/// The platform's tool window of the run console.
pub const RUN_TOOL_WINDOW: &str = "org.devlive.devforge.platform.run";
/// The tool window listing the problems of the project.
pub const PROBLEMS_TOOL_WINDOW: &str = "org.devlive.devforge.platform.problems";
/// The tool window listing the notes left in the code.
pub const TODO_TOOL_WINDOW: &str = "org.devlive.devforge.platform.todo";
/// The platform's tool window of debug sessions.
pub const DEBUG_TOOL_WINDOW: &str = "org.devlive.devforge.platform.debug";
/// The platform's tool window of the AI chat.
pub const AI_CHAT_TOOL_WINDOW: &str = "org.devlive.devforge.platform.aiChat";
pub const AI_AGENT_TOOL_WINDOW: &str = "org.devlive.devforge.platform.aiAgent";
use crate::workspace::{self, Workspaces};

/// What `app/info` answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub os: String,
    pub arch: String,
}

impl AppInfo {
    pub fn current() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
        }
    }
}

static SESSIONS: AtomicU64 = AtomicU64::new(0);

/// The services every session shares.
#[derive(Debug)]
pub struct Core {
    translations: Arc<Translations>,
    workbench: Arc<Workbench>,
    projects: Arc<Projects>,
    documents: Arc<Documents>,
    hot_exit: Arc<HotExit>,
    onboarding: Arc<Onboarding>,
    settings_sync: Arc<SettingsSync>,
    setting_paths: Arc<SettingPaths>,
    licensing: Arc<Licensing>,
    marketplace: Arc<Marketplace>,
    updater: Arc<Updater>,
    telemetry: Arc<Telemetry>,
    ai: Arc<devforge_ai::Ai>,
    ai_egress: Arc<crate::ai_egress::Egress>,
    ai_context: Arc<crate::ai_context::AiContext>,
    ai_chat: Arc<crate::ai_chat::Chat>,
    ai_edits: Arc<crate::ai_edit::Edits>,
    ai_meaning: Arc<crate::ai_meaning::Meaning>,
    ai_agents: Arc<crate::ai_agent::Agents>,
    ai_background: Arc<crate::ai_background::Background>,
    ai_mcp: Arc<crate::ai_mcp::McpServers>,
    ai_acp: Arc<crate::ai_acp::ExternalAgents>,
    downloads: Arc<Downloads>,
    decorations: Arc<Decorations>,
    windows: Arc<Windows>,
    download_consent: Arc<DownloadConsent>,
    menus: Arc<Menus>,
    plugins: Arc<Plugins>,
    grammars: Arc<Grammars>,
    structures: Arc<Structures>,
    formatters: Arc<Formatters>,
    file_styles: Arc<FileStyles>,
    inline_completions: Arc<crate::inline_completions::InlineCompletions>,
    annotators: Arc<Annotators>,
    editor_keys: Arc<EditorKeys>,
    file_editors: Arc<FileEditors>,
    file_types: Arc<FileTypes>,
    file_texts: Arc<crate::file_texts::FileTexts>,
    code_blocks: Arc<CodeBlocks>,
    change_trackers: Arc<ChangeTrackers>,
    accounts: Arc<Accounts>,
    markers: Arc<Markers>,
    console_filters: Arc<ConsoleFilters>,
    new_projects: Arc<NewProjects>,
    generators: Arc<Generators>,
    templates: Arc<Templates>,
    refactorings: Arc<Refactorings>,
    project_files: Arc<Files>,
    file_decorations: Arc<crate::file_decorations::FileDecorations>,
    language_servers: Arc<LanguageServers>,
    executions: Arc<Executions>,
    languages: Arc<Languages>,
    debugger: Arc<Debugger>,
    visited: Arc<crate::visited::Visited>,
    macros: Arc<crate::macros::Macros>,
    find_history: Arc<crate::find_history::FindHistory>,
    workspaces: Arc<Workspaces>,
    libraries: Arc<Libraries>,
    themes: Arc<Themes>,
    icon_themes: Arc<crate::icon_themes::IconThemes>,
    tasks: Arc<Tasks>,
    quit: Arc<QuitGuard>,
    views: Arc<Views>,
    files: Arc<PluginFiles>,
    settings: Arc<SettingsService>,
    search: Arc<Search>,
    find_in_files: Arc<FindInFiles>,
    inspection: Arc<crate::inspection::Inspection>,
    scratches: Arc<crate::scratches::Scratches>,
    folder_comparisons: Arc<crate::folder_compare::FolderComparisons>,
    indexing: Arc<Indexing>,
    declared_indexes: Arc<DeclaredIndexes>,
    backends: Arc<Backends>,
    notices: Arc<Notices>,
}

impl Core {
    pub fn new(
        translations: Translations,
        workbench: Workbench,
        projects: Projects,
        settings: SettingsService,
        store: Arc<Store>,
    ) -> Result<Self> {
        let secrets = Arc::new(devforge_settings::KeyringSecretStore::new());
        Self::with_secrets(translations, workbench, projects, settings, store, secrets)
    }

    /// [`Self::new`], keeping plugins' secrets in `secrets` rather than the system's keyring.
    pub fn with_secrets(
        translations: Translations,
        workbench: Workbench,
        projects: Projects,
        settings: SettingsService,
        store: Arc<Store>,
        secrets: Arc<dyn devforge_settings::SecretStore>,
    ) -> Result<Self> {
        let settings = Arc::new(settings);
        let translations = Arc::new(translations);
        let projects = Arc::new(projects);
        let documents = Arc::new(Documents::new()?);
        // Schemes plugins serve (decompiled sources, say), read through the documents' VFS.
        let file_systems = Arc::new(FileSystems::new(Arc::clone(documents.vfs())));
        let redirects = Arc::downgrade(&file_systems);
        documents.set_redirect(move |path| redirects.upgrade()?.opened_as(path));
        let viewed = Arc::downgrade(&file_systems);
        documents.set_views(move |path| {
            viewed
                .upgrade()
                .map(|systems| systems.views_of(path))
                .unwrap_or_default()
        });
        documents.set_encodings(ChosenEncodings::new(Arc::clone(&store))?);
        // Unsaved changes outlive the application.
        let hot_exit = HotExit::new(
            Arc::clone(&store),
            Arc::clone(&documents),
            Arc::clone(projects.shell()),
            Arc::clone(&settings),
        )?;
        hot_exit.start(hot_exit::INTERVAL);
        let decorations = Arc::new(Decorations::new());
        let forget = Arc::clone(&decorations);
        documents.on_closed(move |id| forget.forget(id));
        let windows: Arc<Windows> = Arc::default();
        if let Some(pages) = projects.shell().pages() {
            let windows = Arc::clone(&windows);
            pages.on_change(move |group| {
                for page in &group.pages {
                    windows.notify(&page.label, crate::window_projects::CHANGED, Value::Null);
                }
            });
        }
        let menus = Arc::new(Menus::new(
            Arc::clone(&translations),
            Arc::clone(&projects),
            Arc::clone(&documents),
            Arc::clone(&windows),
        )?);
        // The interface language follows its setting.
        let language = |settings: &SettingsService| {
            settings
                .values(&[crate::settings::LANGUAGE.to_string()])
                .into_values()
                .next()
                .and_then(|value| value.as_str().map(str::to_string))
                .filter(|locale| locale != "system")
        };
        translations.prefer(language(&settings));
        let (weak_translations, weak_settings) =
            (Arc::downgrade(&translations), Arc::downgrade(&settings));
        settings.observe_keys(move |keys| {
            if keys.iter().any(|key| key == crate::settings::LANGUAGE)
                && let (Some(translations), Some(settings)) =
                    (weak_translations.upgrade(), weak_settings.upgrade())
            {
                translations.prefer(language(&settings));
            }
        });
        // The keys follow the scheme chosen.
        let scheme = |settings: &SettingsService| {
            let chosen = settings.settings().get(crate::settings::KEYMAP);
            chosen.and_then(|id| id.as_str().map(ToString::to_string))
        };
        menus.use_scheme(scheme(&settings));
        let (weak_menus, weak_settings) = (Arc::downgrade(&menus), Arc::downgrade(&settings));
        settings.observe_keys(move |keys| {
            if keys.iter().any(|key| key == crate::settings::KEYMAP)
                && let (Some(menus), Some(settings)) =
                    (weak_menus.upgrade(), weak_settings.upgrade())
            {
                menus.use_scheme(scheme(&settings));
            }
        });
        // Menu texts follow the language.
        let weak = Arc::downgrade(&menus);
        translations.observe(move || {
            if let Some(menus) = weak.upgrade() {
                menus.changed();
            }
        });
        let workbench = Arc::new(workbench);
        // The console of what runs.
        workbench.add_tool_window(ToolWindow {
            id: RUN_TOOL_WINDOW.to_string(),
            plugin: devforge_base::PluginId::parse(crate::i18n::PLATFORM)?,
            title: "toolwindow.run".into(),
            icon: Some("play".into()),
            anchor: Anchor::Bottom,
            has_view: false,
            module: None,
            webview: None,
            version: env!("CARGO_PKG_VERSION").to_string(),
            builtin: Some("run".into()),
            order: 0,
            button: true,
        });
        // What is being debugged: threads, frames and variables.
        workbench.add_tool_window(ToolWindow {
            id: DEBUG_TOOL_WINDOW.to_string(),
            plugin: devforge_base::PluginId::parse(crate::i18n::PLATFORM)?,
            title: "toolwindow.debug".into(),
            icon: Some("bug".into()),
            anchor: Anchor::Bottom,
            has_view: false,
            module: None,
            webview: None,
            version: env!("CARGO_PKG_VERSION").to_string(),
            builtin: Some("debug".into()),
            // After the run console.
            order: 10,
            button: true,
        });
        // The problems of the project's code, once inspected.
        workbench.add_tool_window(ToolWindow {
            id: PROBLEMS_TOOL_WINDOW.to_string(),
            plugin: devforge_base::PluginId::parse(crate::i18n::PLATFORM)?,
            title: "toolwindow.problems".into(),
            icon: Some("triangle-alert".into()),
            anchor: Anchor::Bottom,
            has_view: false,
            module: None,
            webview: None,
            version: env!("CARGO_PKG_VERSION").to_string(),
            builtin: Some("problems".into()),
            order: 15,
            button: true,
        });
        // The notes left in the project's code (TODO, FIXME).
        workbench.add_tool_window(ToolWindow {
            id: TODO_TOOL_WINDOW.to_string(),
            plugin: devforge_base::PluginId::parse(crate::i18n::PLATFORM)?,
            title: "toolwindow.todo".into(),
            icon: Some("list-todo".into()),
            anchor: Anchor::Bottom,
            has_view: false,
            module: None,
            webview: None,
            version: env!("CARGO_PKG_VERSION").to_string(),
            builtin: Some("todo".into()),
            order: 20,
            button: true,
        });
        // Questions to the chat role's model about the code.
        workbench.add_tool_window(ToolWindow {
            id: AI_CHAT_TOOL_WINDOW.to_string(),
            plugin: devforge_base::PluginId::parse(crate::i18n::PLATFORM)?,
            title: "toolwindow.aiChat".into(),
            icon: Some("sparkles".into()),
            anchor: Anchor::Right,
            has_view: false,
            module: None,
            webview: None,
            version: env!("CARGO_PKG_VERSION").to_string(),
            builtin: Some("aiChat".into()),
            order: 0,
            button: true,
        });
        // Tasks the agent carries out with the IDE's tools.
        workbench.add_tool_window(ToolWindow {
            id: AI_AGENT_TOOL_WINDOW.to_string(),
            plugin: devforge_base::PluginId::parse(crate::i18n::PLATFORM)?,
            title: "toolwindow.aiAgent".into(),
            icon: Some("bot".into()),
            anchor: Anchor::Right,
            has_view: false,
            module: None,
            webview: None,
            version: env!("CARGO_PKG_VERSION").to_string(),
            builtin: Some("aiAgent".into()),
            order: 1,
            button: true,
        });
        let grammars = Arc::new(Grammars::new());
        let themes = Arc::new(Themes::new());
        let icon_themes = Arc::new(crate::icon_themes::IconThemes::default());
        let views = Arc::new(Views::new());
        let files = Arc::new(PluginFiles::new());
        let structures = Arc::new(Structures::new());
        // How the languages plugins declare write comments and strings, for the id index.
        let languages = Arc::new(Languages::default());
        // The indexes plugins declare without code.
        let declared_indexes = Arc::new(DeclaredIndexes::default());
        // The names in those indexes goto class and goto symbol search.
        let symbols = Arc::new(SymbolSources::default());
        let formatters = Arc::new(Formatters::default());
        // How files are indented and saved, as rules in the project say.
        let file_styles = Arc::new(FileStyles::default());
        formatters.set_styles(Arc::clone(&file_styles));
        documents.set_styles(Arc::clone(&file_styles));
        let styles = Arc::clone(&file_styles);
        documents.on_saved(move |path| styles.saved(path));
        let file_checkers = FileCheckers::new(
            Arc::clone(&documents),
            Arc::clone(&decorations),
            Arc::clone(&translations),
        );
        let inline_completions = Arc::new(crate::inline_completions::InlineCompletions::default());
        let annotators = Arc::new(Annotators::default());
        let file_editors = Arc::new(FileEditors::default());
        let file_types = Arc::new(FileTypes::new(Arc::clone(&settings)));
        documents.set_file_types(Arc::clone(&file_types));
        file_types.refresh();
        let types = Arc::downgrade(&file_types);
        settings.observe_keys(move |keys| {
            if keys.iter().any(|key| key == crate::file_types::SETTING)
                && let Some(types) = types.upgrade()
            {
                types.refresh();
            }
        });
        {
            let windows = Arc::downgrade(&windows);
            file_editors.on_change(move || {
                if let Some(windows) = windows.upgrade() {
                    windows.notify_all(crate::file_editors::CHANGED, Value::Null);
                }
            });
        }
        let editors = Arc::downgrade(&file_editors);
        documents.set_not_text(move |path| editors.upgrade().is_some_and(|e| e.takes_bytes(path)));
        let file_texts = Arc::new(crate::file_texts::FileTexts::new(Arc::clone(&file_editors)));
        {
            let windows = Arc::downgrade(&windows);
            file_texts.set_ask(move |wanted| {
                if let Some(windows) = windows.upgrade() {
                    windows.notify_all(crate::file_texts::WANTED, wanted);
                }
            });
        }
        let file_operations = Arc::new(FileOperations::default());
        let code_blocks = Arc::new(CodeBlocks::default());
        {
            let windows = Arc::downgrade(&windows);
            code_blocks.on_change(move || {
                if let Some(windows) = windows.upgrade() {
                    windows.notify_all(crate::code_blocks::CHANGED, Value::Null);
                }
            });
        }
        let editor_keys = Arc::new(EditorKeys::default());
        {
            let windows = Arc::downgrade(&windows);
            editor_keys.on_change(move || {
                if let Some(windows) = windows.upgrade() {
                    windows.notify_all(crate::editor_keys::CHANGED, Value::Null);
                }
            });
        }
        let change_trackers = Arc::new(ChangeTrackers::default());
        let accounts = Arc::new(Accounts::default());
        let markers = Arc::new(Markers::default());
        let console_filters = Arc::new(ConsoleFilters::default());
        // Plugins that make new projects; they go in the user's home folder by default.
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(std::path::PathBuf::from);
        let new_projects = Arc::new(NewProjects::new(Arc::clone(projects.shell()), home));
        let generators = Arc::new(Generators::default());
        let templates = Arc::new(Templates::default());
        // Projects' models, imported by plugins and kept across runs.
        let workspaces = Arc::new(Workspaces::new(Some(Arc::clone(&store)))?);
        let file_templates: Arc<crate::file_templates::FileTemplates> = Arc::default();
        let onboarding_steps: Arc<crate::onboarding::Steps> = Arc::default();
        let ai_backend = Arc::new(crate::ai_providers::PluginBackend::default());
        let ai_context = Arc::new(crate::ai_context::AiContext::default());
        let ai_approvals = Arc::new(crate::ai_agent::ApprovalPolicies::default());
        let ai_background = Arc::new(crate::ai_background::Background::default());
        let ai_plugin_tools = Arc::new(crate::ai_plugin_tools::PluginTools::default());
        let ai = Arc::new(devforge_ai::Ai::new(
            Arc::clone(&ai_backend) as Arc<dyn devforge_ai::Backend>
        ));
        let file_decorations = Arc::new(crate::file_decorations::FileDecorations::new(Arc::clone(
            &windows,
        )));
        // What projects run, and their processes.
        let run_types = Arc::new(RunTypes::default());
        let executions = Executions::new(
            Arc::clone(&run_types),
            Arc::clone(projects.shell()),
            Arc::clone(&windows),
        );
        let plugins = Arc::new(Plugins::new(Targets {
            translations: Arc::clone(&translations),
            menus: Arc::clone(menus.registry()),
            workbench: Arc::clone(&workbench),
            grammars: Arc::clone(&grammars),
            themes: Arc::clone(&themes),
            icon_themes: Arc::clone(&icon_themes),
            views: Arc::clone(&views),
            files: Arc::clone(&files),
            settings: Arc::clone(&settings),
            structures: Arc::clone(&structures),
            formatters: Arc::clone(&formatters),
            file_styles: Arc::clone(&file_styles),
            file_checkers: Arc::clone(&file_checkers),
            inline_completions: Arc::clone(&inline_completions),
            annotators: Arc::clone(&annotators),
            editor_keys: Arc::clone(&editor_keys),
            file_editors: Arc::clone(&file_editors),
            code_blocks: Arc::clone(&code_blocks),
            file_operations: Arc::clone(&file_operations),
            key_schemes: Arc::clone(menus.schemes()),
            change_trackers: Arc::clone(&change_trackers),
            accounts: Arc::clone(&accounts),
            markers: Arc::clone(&markers),
            console_filters: Arc::clone(&console_filters),
            new_projects: Arc::clone(&new_projects),
            generators: Arc::clone(&generators),
            templates: Arc::clone(&templates),
            workspaces: Arc::clone(&workspaces),
            run_types: Arc::clone(&run_types),
            languages: Arc::clone(&languages),
            indexes: Arc::clone(&declared_indexes),
            symbols: Arc::clone(&symbols),
            file_systems: Arc::clone(&file_systems),
            file_templates: Arc::clone(&file_templates),
            onboarding_steps: Arc::clone(&onboarding_steps),
            ai: Arc::clone(&ai),
            ai_context: Arc::clone(&ai_context),
            ai_approvals: Arc::clone(&ai_approvals),
            ai_background: Arc::clone(&ai_background),
            ai_tools: Arc::clone(&ai_plugin_tools),
            file_decorations: Arc::clone(&file_decorations),
        }));
        let reach = Arc::downgrade(&plugins);
        structures.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("structure.unavailable"))?
                .call_code(plugin, implementation, method, args)
        });
        let reach = Arc::downgrade(&plugins);
        declared_indexes.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("index.unavailable"))?
                .call_code(plugin, implementation, method, args)
        });
        let reach = Arc::downgrade(&plugins);
        inline_completions.set_caller(move |plugin, implementation, method, args, timeout| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("inline.unavailable"))?
                .call_code_within(plugin, implementation, method, args, timeout)
        });
        let reach = Arc::downgrade(&plugins);
        file_styles.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("language.unavailable"))?
                .call_code_within(plugin, implementation, method, args, STYLE_LIMIT)
        });
        let reach = Arc::downgrade(&plugins);
        formatters.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("format.unavailable"))?
                .call_code(plugin, implementation, method, args)
        });
        let reach = Arc::downgrade(&plugins);
        annotators.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("annotations.unavailable"))?
                .call_code(plugin, implementation, method, args)
        });
        let reach = Arc::downgrade(&plugins);
        accounts.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("accounts.unavailable"))?
                .call_code(plugin, implementation, method, args)
        });
        let reach = Arc::downgrade(&plugins);
        change_trackers.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("changes.unavailable"))?
                .call_code(plugin, implementation, method, args)
        });
        let reach = Arc::downgrade(&plugins);
        markers.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("markers.unavailable"))?
                .call_code(plugin, implementation, method, args)
        });
        let reach = Arc::downgrade(&plugins);
        generators.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("generate.unavailable"))?
                .call_code(plugin, implementation, method, args)
        });
        let reach = Arc::downgrade(&plugins);
        templates.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("templates.unavailable"))?
                .call_code(plugin, implementation, method, args)
        });
        let own = Arc::clone(&settings);
        templates.set_custom(move || {
            own.settings()
                .get(crate::templates::CUSTOM)
                .unwrap_or_default()
        });
        // Kinds of new files kept in settings, the user's own among them: under New at once when
        // they change.
        file_templates.add(
            crate::file_templates::CUSTOM.to_string(),
            crate::file_templates::TemplateSet::own()?,
            &settings
                .settings()
                .get(crate::file_templates::CUSTOM)
                .unwrap_or_default(),
            menus.registry(),
        )?;
        let (kept, shown) = (Arc::downgrade(&settings), Arc::downgrade(&menus));
        let kinds = Arc::clone(&file_templates);
        settings.observe_keys(move |keys| {
            if let (Some(settings), Some(menus)) = (kept.upgrade(), shown.upgrade()) {
                let value = |key: &str| settings.settings().get(key).unwrap_or_default();
                if let Err(error) = kinds.refresh(keys, value, menus.registry()) {
                    tracing::warn!(%error, "file templates were not taken");
                }
            }
        });
        let reach = Arc::downgrade(&plugins);
        workspaces.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("workspace.unavailable"))?
                .call_code(plugin, implementation, method, args)
        });
        let reach = Arc::downgrade(&plugins);
        file_checkers.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("plugin.not-running"))?
                .call_code(plugin, implementation, method, args)
        });
        let shell = Arc::clone(projects.shell());
        file_checkers.follow(move |window| shell.project_of(window));
        // Plugins hear of files opened in editors and saved, such as to keep their history.
        let told = Arc::downgrade(&plugins);
        documents.on_opened(move |window, snapshot| {
            if let (Some(plugins), Some(path)) = (told.upgrade(), snapshot.path.to_local()) {
                plugins.broadcast(
                    crate::plugins::DOCUMENT_OPENED,
                    &serde_json::json!({ "window": window, "path": path }),
                );
            }
        });
        let told = Arc::downgrade(&plugins);
        documents.on_saved(move |path| {
            if let Some(plugins) = told.upgrade() {
                plugins.broadcast(
                    crate::plugins::DOCUMENT_SAVED,
                    &serde_json::json!({ "path": path }),
                );
            }
        });
        let told = Arc::downgrade(&plugins);
        documents.on_file_moved(move |from, to| {
            if let Some(plugins) = told.upgrade() {
                plugins.broadcast(
                    crate::file_operations::MOVED,
                    &serde_json::json!({ "from": from, "to": to }),
                );
            }
        });
        let reach = Arc::downgrade(&plugins);
        file_operations.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("plugin.not-running"))?
                .call_code_within(
                    plugin,
                    implementation,
                    method,
                    args,
                    crate::file_operations::TIMEOUT,
                )
        });
        documents.on_files_deleting(move |paths| file_operations.deleting(paths));
        let libraries = Arc::new(Libraries::new(
            Arc::clone(&workspaces),
            Arc::clone(&file_systems),
        ));
        let reach = Arc::downgrade(&plugins);
        libraries.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("plugin.not-running"))?
                .call_code(plugin, implementation, method, args)
        });
        plugins.set_libraries(Arc::clone(&libraries));
        let told = Arc::downgrade(&plugins);
        libraries.on_changed(move |root| {
            if let Some(plugins) = told.upgrade() {
                plugins.broadcast(
                    crate::libraries::CHANGED_EVENT,
                    &serde_json::json!({ "project": root }),
                );
            }
        });
        let told = Arc::downgrade(&plugins);
        let outdated = Arc::downgrade(&libraries);
        workspaces.on_changed(move |root, diff| {
            if let Some(libraries) = outdated.upgrade() {
                libraries.changed(Some(root));
            }
            if let Some(plugins) = told.upgrade() {
                plugins.broadcast(
                    workspace::CHANGED_EVENT,
                    &serde_json::json!({ "project": root.display().to_string(), "diff": diff }),
                );
            }
        });
        // Saving a build file imports its project again, off the thread that saved it.
        let reimport = Arc::downgrade(&workspaces);
        documents.on_saved(move |path| {
            let Some(workspaces) = reimport.upgrade() else {
                return;
            };
            for root in workspaces.affected_by(path) {
                let workspaces = Arc::clone(&workspaces);
                let started = std::thread::Builder::new()
                    .name("project-import".into())
                    .spawn(move || workspaces.import(&root));
                if let Err(error) = started {
                    tracing::warn!(%error, "a project was not imported again");
                }
            }
        });
        plugins.set_shell(Arc::clone(projects.shell()));
        // Language servers plugins declare, for the documents of projects' windows.
        let language_servers = LanguageServers::new(
            Arc::clone(&documents),
            Arc::clone(&decorations),
            Arc::clone(projects.shell()),
        );
        language_servers.follow(&documents);
        language_servers.set_languages(Arc::clone(&languages));
        let served = Arc::downgrade(&file_systems);
        language_servers.set_scheme_owner(move |scheme| served.upgrade()?.owner(scheme));
        // A plugin routed the problems of its language gives them with its structure.
        let routing = Arc::downgrade(&language_servers);
        language_servers.set_structures(Arc::downgrade(&structures));
        structures.set_problems_from(move |plugin, path| {
            routing
                .upgrade()
                .is_some_and(|servers| servers.problems_from(plugin, path))
        });
        // Another route for problems: the pages ask the structure of their files again.
        let (shown, providers) = (Arc::downgrade(&windows), Arc::downgrade(&structures));
        settings.observe_keys(move |keys| {
            if !keys
                .iter()
                .any(|key| key == crate::capability_routes::ROUTES)
            {
                return;
            }
            if let (Some(windows), Some(providers)) = (shown.upgrade(), providers.upgrade()) {
                for plugin in providers.plugins() {
                    windows.notify_all(
                        crate::structure::STALE,
                        serde_json::json!({ "plugin": plugin }),
                    );
                }
            }
        });
        language_servers.set_settings(Arc::clone(&settings));
        let reach = Arc::downgrade(&plugins);
        language_servers.set_windows(Arc::clone(&windows));
        language_servers.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("language.unavailable"))?
                .call_code(plugin, implementation, method, args)
        });
        plugins.set_language_servers(Arc::clone(&language_servers));
        let reach = Arc::downgrade(&plugins);
        file_systems.set_caller(move |plugin, implementation, method, args, timeout| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("vfs.unavailable"))?
                .call_code_within(plugin, implementation, method, args, timeout)
        });
        let reach = Arc::downgrade(&plugins);
        new_projects.set_caller(move |plugin, implementation, method, args, timeout| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("new-project.unavailable"))?
                .call_code_within(plugin, implementation, method, args, timeout)
        });
        let reach = Arc::downgrade(&plugins);
        executions.set_caller(move |plugin, implementation, method, args, timeout| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("run.unavailable"))?
                .call_code_within(plugin, implementation, method, args, timeout)
        });
        // Programs and folders that settings name, which plugins find.
        let setting_paths = Arc::new(SettingPaths::new(
            Arc::clone(&settings),
            Arc::clone(projects.shell()),
        ));
        let reach = Arc::downgrade(&plugins);
        setting_paths.set_caller(move |plugin, implementation, method, args, timeout| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("settings.detect.unavailable"))?
                .call_code_within(plugin, implementation, method, args, timeout)
        });
        // Debug adapters plugins declare, and the sessions of what is debugged.
        let debug_adapters = Arc::new(DebugAdapters::default());
        plugins.set_debug_adapters(Arc::clone(&debug_adapters));
        let debugger = Debugger::new(
            debug_adapters,
            Arc::clone(&store),
            Arc::clone(projects.shell()),
            Arc::clone(&windows),
        )?;
        let reach = Arc::downgrade(&plugins);
        debugger.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("debug.unavailable"))?
                .call_code_within(
                    plugin,
                    implementation,
                    method,
                    args,
                    crate::debugger::ADAPTER_TIMEOUT,
                )
        });
        executions.set_debugger(Arc::clone(&debugger));
        let visited = Arc::new(crate::visited::Visited::new(
            Arc::clone(&store),
            Arc::clone(projects.shell()),
            Arc::clone(&windows),
        )?);
        let macros = Arc::new(crate::macros::Macros::new(Arc::clone(&store))?);
        let find_history = Arc::new(crate::find_history::FindHistory::new(Arc::clone(&store))?);
        let search = Arc::new(Search::new(
            Arc::clone(projects.shell()),
            Arc::clone(&menus),
            Arc::clone(&settings),
            Arc::clone(&translations),
        ));
        let told = Arc::clone(&windows);
        search.set_on_change(move || told.notify_all(crate::search::FILES_CHANGED, Value::Null));
        let folder_comparisons = Arc::new(crate::folder_compare::FolderComparisons::new(
            Arc::clone(&documents),
        ));
        let scratches = Arc::new(crate::scratches::Scratches::new(
            Arc::clone(&documents),
            Arc::clone(projects.shell()),
        ));
        let inspection = Arc::new(crate::inspection::Inspection::new(
            Arc::clone(&search),
            Arc::clone(&documents),
            Arc::clone(&structures),
            Arc::clone(&file_checkers),
        ));
        let reach = Arc::downgrade(&plugins);
        inspection.set_caller(move |plugin, implementation, method, args| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("plugin.not-running"))?
                .call_code_within(
                    plugin,
                    implementation,
                    method,
                    args,
                    crate::inspection::CALL_TIMEOUT,
                )
        });
        let find_in_files = Arc::new(FindInFiles::new(
            Arc::clone(&search),
            Arc::clone(&documents),
        ));
        // Plugins' own code, behind their UI modules.
        // Background tasks: the platform's and those plugins run.
        let tasks = Arc::new(Tasks::new());
        language_servers.set_tasks(Arc::downgrade(&tasks));
        // The projects' indexes, kept up to date as tasks.
        let indexing = Indexing::new(
            Arc::clone(projects.shell()),
            Arc::clone(&tasks),
            Arc::clone(&windows),
            Arc::clone(&documents),
        );
        // Text searches narrow their files with it.
        indexing.add_indexer(Arc::new(devforge_index::TrigramIndexer));
        // Searches for the uses of a name narrow their files with it; it follows the languages.
        indexing.add_indexer(Arc::new(IdIndexer::new(languages.languages())));
        let (reach, source) = (Arc::downgrade(&indexing), Arc::downgrade(&languages));
        languages.on_change(move || {
            if let (Some(indexing), Some(languages)) = (reach.upgrade(), source.upgrade()) {
                // First, as the indexes leave these folders out.
                crate::own_files::declare(languages.folders());
                indexing.replace_indexer(Arc::new(IdIndexer::new(languages.languages())));
            }
        });
        {
            let (indexing, declared, symbols) = (
                Arc::downgrade(&indexing),
                Arc::downgrade(&declared_indexes),
                Arc::clone(&symbols),
            );
            ai_context.set_symbols(move |root, query, limit| {
                let (Some(indexing), Some(declared)) = (indexing.upgrade(), declared.upgrade())
                else {
                    return Vec::new();
                };
                symbols
                    .find(&indexing, &declared, root, query, false, limit)
                    .into_iter()
                    .map(|found| (found.name, found.path, found.offset))
                    .collect()
            });
        }
        let agent_symbols = Arc::clone(&symbols);
        search.set_symbols(
            Arc::clone(&indexing),
            Arc::clone(&declared_indexes),
            symbols,
        );
        find_in_files.set_indexing(Arc::clone(&indexing));
        let (reach, source) = (Arc::downgrade(&indexing), Arc::downgrade(&declared_indexes));
        declared_indexes.on_change(move || {
            if let (Some(indexing), Some(declared)) = (reach.upgrade(), source.upgrade()) {
                indexing.set_declared(&declared.indexers());
            }
        });
        let downloads = Arc::new(Downloads::new(Arc::clone(&settings)));
        // Shared index bundles come from the server the settings name, when they name one.
        let (fetching, reading) = (Arc::clone(&downloads), Arc::clone(&settings));
        declared_indexes.shared().set_fetch(move |key, dest| {
            let base = reading
                .settings()
                .get(SHARED_URL_KEY)
                .and_then(|value| value.as_str().map(str::to_string))
                .unwrap_or_default();
            let base = base.trim().trim_end_matches('/');
            if base.is_empty() {
                return Ok(false);
            }
            let request = DownloadRequest::new(format!("{base}/{key}.dfsi"), dest);
            fetching.downloader()?.download(
                &request,
                &devforge_base::CancellationToken::new(),
                &mut |_| {},
            )?;
            Ok(true)
        });
        let download_consent = Arc::new(DownloadConsent::new(
            Arc::clone(&settings),
            Arc::clone(&windows),
        ));
        let network = Arc::new(
            PluginNetwork::new(Arc::clone(&downloads), Arc::clone(&settings))
                .with_tasks(Arc::clone(&tasks))
                .with_consent(Arc::clone(&download_consent)),
        );
        let cancelled = Arc::downgrade(&plugins);
        let stopping = Arc::downgrade(&network);
        tasks.set_cancel_hook(move |plugin, key| {
            if let Some(network) = stopping.upgrade() {
                network.task_cancelled(plugin, key);
            }
            if let Some(resources) = cancelled.upgrade().and_then(|p| p.resources().cloned()) {
                resources.task_cancelled(plugin, key);
            }
            if let Some(plugins) = cancelled.upgrade() {
                plugins.send_event(
                    plugin,
                    tasks::CANCELLED_EVENT,
                    &serde_json::json!({ "key": key }),
                );
            }
        });
        let retried = Arc::downgrade(&plugins);
        let named = Arc::downgrade(&plugins);
        download_consent.set_names(move |plugin| {
            let record = named.upgrade()?.registry().get(plugin)?;
            Some(record.manifest.plugin.name.clone())
        });
        let retried_consent = Arc::clone(&download_consent);
        tasks.set_retry_hook(move |plugin, key| {
            retried_consent.ask_again(plugin);
            if let Some(plugins) = retried.upgrade() {
                plugins.send_event(
                    plugin,
                    tasks::RETRY_EVENT,
                    &serde_json::json!({ "key": key }),
                );
            }
        });
        let (weak_plugins, stopped) = (Arc::downgrade(&plugins), Arc::downgrade(&tasks));
        plugins.observe(move || {
            if let (Some(plugins), Some(tasks)) = (weak_plugins.upgrade(), stopped.upgrade()) {
                tasks.retain_plugins(&plugins.running_plugins());
            }
        });
        let notices = Arc::new(Notices::new(Arc::clone(&windows)));
        notices.set_plugins(Arc::downgrade(&plugins));
        let asked_shell = Arc::clone(projects.shell());
        notices.set_projects(move |window| asked_shell.project_of(window));
        let told = Arc::downgrade(&notices);
        language_servers.set_missing(move |def, project, text| {
            if let Some(notices) = told.upgrade() {
                notices.missing_server(&def.plugin, &def.id, project, text);
            }
        });
        let (weak_plugins, kept_notices) = (Arc::downgrade(&plugins), Arc::downgrade(&notices));
        plugins.observe(move || {
            if let (Some(plugins), Some(notices)) = (weak_plugins.upgrade(), kept_notices.upgrade())
            {
                notices.retain_plugins(&plugins.running_plugins());
            }
        });
        plugins.set_backend_host(Arc::new(
            BackendEvents::new(
                Arc::clone(&windows),
                Arc::clone(&views),
                Arc::clone(&tasks),
                Arc::downgrade(&plugins),
            )
            .with_network(network)
            .with_documents(Arc::clone(&documents))
            .with_secrets(Arc::clone(&secrets))
            .with_notices(Arc::clone(&notices))
            .with_workspaces(Arc::clone(&workspaces))
            .with_libraries(Arc::clone(&libraries))
            .with_indexes(Arc::clone(&declared_indexes), Arc::clone(&indexing))
            .with_settings(Arc::clone(&settings))
            .with_executions(Arc::clone(&executions))
            .with_search(Arc::clone(&search))
            .with_decorations(Arc::clone(&file_decorations))
            .with_checkers(Arc::clone(&file_checkers))
            .with_ai(Arc::clone(&ai_backend)),
        ));
        ai_backend.set_plugins(Arc::downgrade(&plugins));
        let reach = Arc::downgrade(&plugins);
        ai_context.set_caller(move |plugin, implementation, method, args, timeout| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("ai.context-unavailable"))?
                .call_code_within(plugin, implementation, method, args, timeout)
        });
        let reach = Arc::downgrade(&plugins);
        ai_plugin_tools.set_caller(move |plugin, implementation, method, args, timeout| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("ai.tool-unavailable"))?
                .call_code_within(plugin, implementation, method, args, timeout)
        });
        let reach = Arc::downgrade(&plugins);
        ai_background.set_caller(move |plugin, implementation, method, args, timeout| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("ai.background-unavailable"))?
                .call_code_within(plugin, implementation, method, args, timeout)
        });
        let reach = Arc::downgrade(&plugins);
        ai_approvals.set_caller(move |plugin, implementation, method, args, timeout| {
            reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("ai.policy-unavailable"))?
                .call_code_within(plugin, implementation, method, args, timeout)
        });
        let reach = Arc::downgrade(&documents);
        ai_context.set_open_text(move |path| reach.upgrade()?.text_of(path));
        ai_context.set_file_texts(Arc::clone(&file_texts));
        // A plugin hears of changes to its settings, wherever they come from.
        let (weak_plugins, weak_settings) = (Arc::downgrade(&plugins), Arc::downgrade(&settings));
        settings.observe_keys(move |keys| {
            if let (Some(plugins), Some(settings)) =
                (weak_plugins.upgrade(), weak_settings.upgrade())
            {
                settings.tell_owners(keys, |owner, event| {
                    plugins.send_event(owner, crate::settings::PLUGIN_CHANGED_EVENT, event);
                });
            }
        });
        // Quitting asks first, telling what it would drop.
        let (dirty, running, kept) = (
            Arc::clone(&documents),
            Arc::clone(&tasks),
            Arc::clone(&hot_exit),
        );
        let saver = Arc::clone(&documents);
        debugger.set_saver(move |project| saver.save_under(project).map(drop));
        let (saver, chosen) = (Arc::clone(&documents), Arc::clone(&settings));
        executions.set_history(Arc::new(RunHistory::new(Arc::clone(&store))?));
        let (texts, listed) = (Arc::clone(&documents), Arc::clone(&search));
        executions.set_files(
            move |path| texts.readable(path),
            move |window| {
                let Some((root, files)) = listed.project_files(window) else {
                    return Vec::new();
                };
                files.iter().map(|(path, _)| root.join(path)).collect()
            },
        );
        let modules = Arc::clone(&workspaces);
        executions.set_modules(move |project, path| {
            let model = modules.get(project)?.project;
            let path = devforge_vfs::VfsPath::from_local(path).ok()?;
            let (module, _) = model.locate(&path)?;
            serde_json::to_value(module).ok()
        });
        executions.set_before(move |project| {
            saver.save_under(project)?;
            Ok(chosen
                .settings()
                .get(crate::settings::BUILD_BEFORE_RUN)
                .and_then(|value| value.as_bool())
                .unwrap_or(true))
        });
        let saver = Arc::clone(&documents);
        let quit = Arc::new(QuitGuard::new(
            Arc::clone(projects.shell()),
            Arc::clone(&windows),
            Arc::clone(&settings),
            move || Pending {
                // Kept unsaved changes are not lost by quitting.
                unsaved: if kept.enabled() {
                    0
                } else {
                    dirty.manager().dirty_documents().len()
                },
                tasks: running
                    .list()
                    .iter()
                    .filter(|task| !task.state.is_finished())
                    .count(),
            },
            move || saver.save_all(),
        ));
        let (shell, sizes) = (Arc::clone(projects.shell()), Arc::clone(&settings));
        menus.set_zoom(move |zoom| crate::zoom::change(&shell, &sizes, zoom))?;
        let asker = Arc::downgrade(&quit);
        menus.set_quit(move |window| {
            if let Some(quit) = asker.upgrade() {
                quit.quit(window);
            }
        });
        let ai_egress = Arc::new(crate::ai_egress::Egress::new(
            Arc::clone(&settings),
            Arc::clone(&store),
        )?);
        let ai_chat = Arc::new(crate::ai_chat::Chat::new(
            Arc::clone(&store),
            Arc::clone(&ai),
            Arc::clone(&ai_egress),
            Arc::clone(&ai_context),
        )?);
        let ai_edits = Arc::new(crate::ai_edit::Edits::new(
            Arc::clone(&ai),
            Arc::clone(&ai_egress),
            Arc::clone(&languages),
        ));
        plugins.set_ai_edits(Arc::clone(&ai_edits));
        let ai_meaning = Arc::new(crate::ai_meaning::Meaning::new(
            Arc::clone(&ai),
            Arc::clone(&ai_egress),
        ));
        plugins.set_ai_meaning(Arc::clone(&ai_meaning));
        let ai_agents = Arc::new(crate::ai_agent::Agents::new(
            Arc::clone(&store),
            Arc::clone(&ai),
            Arc::clone(&ai_egress),
            Arc::clone(&ai_context),
            ai_approvals,
            ai_plugin_tools,
        )?);
        let ai_mcp = Arc::new(crate::ai_mcp::McpServers::new(
            Arc::clone(&settings),
            Arc::clone(&ai_egress),
            secrets,
            crate::ai_mcp::http_sender(Arc::clone(&downloads)),
        ));
        ai_agents.set_mcp(Arc::clone(&ai_mcp));
        ai_context.set_servers(Arc::clone(&ai_mcp));
        plugins.set_ai_agents(Arc::clone(&ai_agents));
        // Each finished AI audit record goes to the running plugins allowed to read them
        // (`ai = ["audit"]`), as `ai.audited`, for an organization's central audit.
        let reach = Arc::downgrade(&plugins);
        ai_egress.set_audited(Arc::new(move |record| {
            let Some(plugins) = reach.upgrade() else {
                return;
            };
            let Ok(event) = serde_json::to_value(record) else {
                return;
            };
            for id in plugins.running_plugins() {
                let allowed = plugins.registry().get(&id).is_some_and(|plugin| {
                    plugin
                        .manifest
                        .permissions
                        .ai
                        .iter()
                        .any(|entry| entry == "audit")
                });
                if allowed {
                    plugins.send_event(&id, crate::ai_egress::AUDITED, &event);
                }
            }
        }));
        // Each session's end goes to the running plugins allowed to run agents
        // (`ai = ["agent"]`), as `ai.agentFinished`; each knows its own sessions.
        let reach = Arc::downgrade(&plugins);
        ai_agents.set_finished(Arc::new(move |event| {
            let Some(plugins) = reach.upgrade() else {
                return;
            };
            for id in plugins.running_plugins() {
                let allowed = plugins.registry().get(&id).is_some_and(|plugin| {
                    plugin
                        .manifest
                        .permissions
                        .ai
                        .iter()
                        .any(|entry| entry == "agent")
                });
                if allowed {
                    plugins.send_event(&id, crate::ai_agent::FINISHED, event);
                }
            }
        }));
        let reach = Arc::downgrade(&documents);
        ai_agents.set_open_text(move |path| reach.upgrade()?.text_of(path));
        ai_agents.set_file_texts(Arc::clone(&file_texts));
        let refactorings = Arc::new(Refactorings::default());
        let (reach, undoing) = (Arc::downgrade(&documents), Arc::clone(&refactorings));
        let read = Arc::downgrade(&documents);
        ai_agents.set_files(
            move |path| Refactorings::read(read.upgrade()?.as_ref(), path),
            move |undo| {
                let documents = reach
                    .upgrade()
                    .ok_or_else(|| devforge_base::Error::new("ai.tool-unavailable"))?;
                undoing.undo_kept_elsewhere(&documents, undo)
            },
        );
        let (reach, applying) = (Arc::downgrade(&documents), Arc::clone(&refactorings));
        ai_agents.set_apply(move |set| {
            let documents = reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("ai.tool-unavailable"))?;
            applying.apply_kept_elsewhere(&documents, set)
        });
        let ai_acp = Arc::new(crate::ai_acp::ExternalAgents::new(
            Arc::clone(&settings),
            Arc::clone(&ai_egress),
        ));
        let (read, apply, undo) = (
            Arc::downgrade(&documents),
            Arc::downgrade(&documents),
            Arc::downgrade(&documents),
        );
        let (applying, undoing) = (Arc::clone(&refactorings), Arc::clone(&refactorings));
        let gone = || devforge_base::Error::new("ai.tool-unavailable");
        ai_acp.set_files(crate::ai_acp::FileHost {
            read: Box::new(move |path| Refactorings::read(read.upgrade()?.as_ref(), path)),
            apply: Box::new(move |set| {
                let documents = apply.upgrade().ok_or_else(gone)?;
                applying.apply_kept_elsewhere(&documents, set)
            }),
            undo: Box::new(move |kept| {
                let documents = undo.upgrade().ok_or_else(gone)?;
                undoing.undo_kept_elsewhere(&documents, kept)
            }),
        });
        let ide = Arc::new(agent_ide(
            &documents,
            &decorations,
            &refactorings,
            (&indexing, &declared_indexes, agent_symbols),
            &structures,
            &translations,
        ));
        ai_agents.add_tools(crate::ai_ide_tools::tools(&ide));
        ai_agents.lend(&ide);
        let (reach, applying) = (Arc::downgrade(&documents), Arc::clone(&refactorings));
        let code = crate::ai_code_reach::Links {
            waited: Arc::default(),
            documents: Arc::downgrade(&documents),
            servers: Arc::downgrade(&language_servers),
            executions: Arc::downgrade(&executions),
            decorations: Arc::downgrade(&decorations),
            translations: Arc::downgrade(&translations),
            windows: Arc::downgrade(&windows),
            formatters: Arc::downgrade(&formatters),
            shell: Arc::clone(projects.shell()),
            ide: Arc::clone(&ide),
        }
        .code(Box::new(move |set| {
            let documents = reach
                .upgrade()
                .ok_or_else(|| devforge_base::Error::new("ai.tool-unavailable"))?;
            applying.apply_kept_elsewhere(&documents, set)
        }));
        let code = Arc::new(code);
        ai_agents.add_tools(crate::ai_code_tools::tools(&code, &ide));
        ai_agents.add_tools(crate::ai_debug::tools(&crate::ai_debug::Debugging {
            executions: Arc::downgrade(&executions),
            debugger: Arc::downgrade(&debugger),
            windows: Arc::downgrade(&windows),
            shell: Arc::clone(projects.shell()),
        }));
        ai_agents.add_tool(Arc::new(crate::ai_meaning::SearchMeaning(Arc::clone(
            &ai_meaning,
        ))));
        ai_agents.add_tool(Arc::new(crate::ai_view::ViewPage));
        ai_agents.add_tool(Arc::new(crate::ai_task_list::UpdateTasks));
        ai_agents.add_tool(Arc::new(crate::ai_questions::AskUser));
        ai_agents.add_tool(Arc::new(crate::ai_subagents::Investigate));
        ai_agents.add_tool(Arc::new(crate::ai_skills::UseSkill(Arc::clone(
            ai_agents.egress(),
        ))));
        ai_agents.add_tool(Arc::new(crate::ai_personal::Recall(Arc::clone(
            ai_agents.egress(),
        ))));
        ai_agents.add_tool(Arc::new(crate::ai_personal::Remember(Arc::clone(
            ai_agents.egress(),
        ))));
        let reading = Arc::clone(&downloads);
        let get: Arc<crate::ai_web::Get> = Arc::new(move |url, limit| {
            let read = reading.downloader()?.read_small(url, limit)?;
            Ok(crate::ai_web::Page {
                content_type: read.content_type,
                text: String::from_utf8_lossy(&read.body).into_owned(),
            })
        });
        let (reading, allowing) = (Arc::clone(&downloads), Arc::clone(&settings));
        let page: Arc<crate::ai_web::Get> = Arc::new(move |url, limit| {
            // The user's own word: a project could open the computer's network with it.
            let allowed = allowing.user_values().remove(crate::ai_web::PRIVATE_HOSTS);
            let allowed: Vec<String> = allowed
                .and_then(|hosts| serde_json::from_value(hosts).ok())
                .unwrap_or_default();
            let read = reading.downloader()?.read_public(url, limit, &allowed)?;
            Ok(crate::ai_web::Page {
                content_type: read.content_type,
                text: String::from_utf8_lossy(&read.body).into_owned(),
            })
        });
        ai_agents.add_tool(Arc::new(crate::ai_web::ReadPage(page)));
        let searching = Arc::clone(&settings);
        ai_agents.add_tool(Arc::new(crate::ai_web::SearchWeb {
            get,
            url: Box::new(move || {
                let set = searching.settings();
                let url = set.get(crate::ai_web::SEARCH_URL);
                url.and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_default()
            }),
        }));
        ai_agents.set_code(code);
        ai_context.set_problems(move |root, ignore| {
            crate::ai_ide_tools::open_problems(&ide, root, ignore)
        });
        let telemetry = Arc::new(Telemetry::built_in(
            Arc::clone(&settings),
            Arc::clone(&store),
            Arc::clone(&downloads),
        )?);
        telemetry.observe(menus.commands(), Arc::clone(plugins.registry()));
        let settings_sync = Arc::new(SettingsSync::new(
            Arc::clone(&store),
            Arc::clone(&settings),
            Arc::clone(&menus),
        )?);
        settings_sync.set_shell(Arc::clone(projects.shell()));
        let onboarding = Arc::new(Onboarding::new(
            devforge_base::PluginId::parse(crate::i18n::PLATFORM)?,
            store,
            Arc::clone(&plugins),
            Arc::clone(&settings),
            Arc::clone(&menus),
            onboarding_steps,
        )?);
        onboarding.set_shell(Arc::clone(projects.shell()));
        let licensing = Arc::new(Licensing::new(
            Arc::clone(&plugins),
            Arc::clone(projects.shell()),
        ));
        licensing.tell(&windows);
        let marketplace = Arc::new(Marketplace::new(
            Arc::clone(&plugins),
            Arc::clone(&downloads),
            Arc::clone(&settings),
        ));
        marketplace.set_windows(Arc::clone(&windows));
        file_types.set_knowledge(Knowledge {
            knows: {
                let (market, editors, grammars, structures) = (
                    Arc::downgrade(&marketplace),
                    Arc::clone(&file_editors),
                    Arc::clone(&grammars),
                    Arc::clone(&structures),
                );
                Box::new(move |path| {
                    grammars.for_path(path).is_some()
                        || structures.provider_for(path).is_some()
                        || editors.takes(path)
                        || path.file_name().is_some_and(|name| {
                            market
                                .upgrade()
                                .is_some_and(|market| market.knows(&name.to_string_lossy()))
                        })
                })
            },
            kinds: {
                let grammars = Arc::clone(&grammars);
                Box::new(move || {
                    let endings = grammars.endings().into_iter();
                    endings
                        .map(|(name, ending)| Known { name, ending })
                        .collect()
                })
            },
            bytes: {
                let editors = Arc::clone(&file_editors);
                Box::new(move || editors.takes_any())
            },
        });
        let keys = Arc::downgrade(&licensing);
        marketplace.set_license(move || keys.upgrade()?.download_key());
        let market = Arc::downgrade(&marketplace);
        licensing.observe(move |_| {
            if let Some(marketplace) = market.upgrade() {
                marketplace.license_changed();
            }
        });
        let updater = Arc::new(Updater::new(
            Arc::clone(&downloads),
            Arc::clone(&settings),
            Source::built_in(),
        ));
        updater.set_windows(Arc::clone(&windows));
        let backends = Arc::new(Backends::new(
            Arc::clone(&plugins),
            Arc::clone(projects.shell()),
        ));
        views.set_plugin_providers(Arc::new(BackendProviders(Arc::clone(&backends))));
        // Menus show plugins' actions; refresh them whenever plugins change.
        let weak_menus = Arc::downgrade(&menus);
        plugins.observe(move || {
            if let Some(menus) = weak_menus.upgrade() {
                menus.changed();
            }
        });
        let project_files = Arc::new(Files::new(
            Arc::clone(&projects),
            Arc::clone(&documents),
            file_templates,
            Arc::clone(&workspaces),
            Arc::clone(&languages),
        ));
        Ok(Self {
            translations,
            workbench,
            projects,
            documents,
            hot_exit,
            onboarding,
            settings_sync,
            setting_paths,
            licensing,
            marketplace,
            updater,
            telemetry,
            ai,
            ai_egress,
            ai_context,
            ai_chat,
            ai_edits,
            ai_meaning,
            ai_agents,
            ai_background,
            ai_mcp,
            ai_acp,
            downloads,
            decorations,
            windows,
            menus,
            plugins,
            grammars,
            structures,
            formatters,
            file_styles,
            inline_completions,
            annotators,
            editor_keys,
            file_editors,
            file_types,
            file_texts,
            code_blocks,
            change_trackers,
            accounts,
            markers,
            console_filters,
            new_projects,
            languages,
            generators,
            templates,
            refactorings,
            project_files,
            file_decorations,
            language_servers,
            executions,
            debugger,
            visited,
            macros,
            find_history,
            workspaces,
            libraries,
            themes,
            icon_themes,
            tasks,
            quit,
            download_consent,
            views,
            files,
            settings,
            search,
            find_in_files,
            inspection,
            scratches,
            folder_comparisons,
            indexing,
            declared_indexes,
            backends,
            notices,
        })
    }

    pub fn documents(&self) -> &Arc<Documents> {
        &self.documents
    }

    /// Keeps unsaved changes across runs (see [`HotExit`]).
    pub fn hot_exit(&self) -> &Arc<HotExit> {
        &self.hot_exit
    }

    /// Downloads with the network settings (proxy, certificates, mirrors).
    pub fn downloads(&self) -> &Arc<Downloads> {
        &self.downloads
    }

    pub fn decorations(&self) -> &Arc<Decorations> {
        &self.decorations
    }

    /// Files plugins hand to the page.
    pub fn plugin_files(&self) -> &Arc<PluginFiles> {
        &self.files
    }

    pub fn themes(&self) -> &Arc<Themes> {
        &self.themes
    }

    pub fn settings(&self) -> &Arc<SettingsService> {
        &self.settings
    }

    /// Asks before quitting (see [`QuitGuard`]).
    /// Keeps the resources plugins download in `root`.
    pub fn use_resources(&self, root: std::path::PathBuf) -> Result<()> {
        let resources = PluginResources::new(
            root,
            Arc::clone(&self.downloads),
            Arc::clone(&self.settings),
        )?
        .with_tasks(Arc::clone(&self.tasks))
        .with_consent(Arc::clone(&self.download_consent));
        self.plugins.set_resources(Arc::new(resources));
        Ok(())
    }

    /// Stops what runs outside the IDE before it ends.
    pub fn exiting(&self) {
        self.telemetry.flush(true);
        self.language_servers.stop_all();
        self.executions.stop_all();
        self.debugger.stop_all();
    }

    pub fn quit(&self) -> &Arc<QuitGuard> {
        &self.quit
    }

    /// The language servers, and how their answers are routed.
    pub fn language_servers(&self) -> &Arc<LanguageServers> {
        &self.language_servers
    }

    /// The projects' indexes.
    /// The files that belong to no project.
    pub fn scratches(&self) -> &Arc<crate::scratches::Scratches> {
        &self.scratches
    }

    pub fn indexing(&self) -> &Arc<Indexing> {
        &self.indexing
    }

    /// The indexes plugins contribute, and the shared bundles mounted in projects.
    pub fn declared_indexes(&self) -> &Arc<DeclaredIndexes> {
        &self.declared_indexes
    }

    pub fn plugins(&self) -> &Arc<Plugins> {
        &self.plugins
    }

    /// Usage statistics and crash reports, when the user agrees.
    pub fn telemetry(&self) -> &Arc<Telemetry> {
        &self.telemetry
    }

    /// AI providers and models.
    pub fn ai(&self) -> &Arc<devforge_ai::Ai> {
        &self.ai
    }

    /// Search of the projects by meaning.
    pub fn ai_meaning(&self) -> &Arc<crate::ai_meaning::Meaning> {
        &self.ai_meaning
    }

    /// What may be sent to models, and the record of what was.
    pub fn ai_egress(&self) -> &Arc<crate::ai_egress::Egress> {
        &self.ai_egress
    }

    /// Updates of the application itself.
    pub fn updater(&self) -> &Arc<Updater> {
        &self.updater
    }

    /// The first run.
    pub fn onboarding(&self) -> &Arc<Onboarding> {
        &self.onboarding
    }

    /// Plugins offered by plugin repositories.
    pub fn marketplace(&self) -> &Arc<Marketplace> {
        &self.marketplace
    }

    /// The edition and its activation; a distribution installs its licensing here.
    pub fn licensing(&self) -> &Arc<Licensing> {
        &self.licensing
    }

    /// Loads the installed plugins (see [`Plugins::load`]) and refreshes the menus.
    pub fn load_plugins(
        &self,
        roots: &[(PluginDirs, Origin)],
        disabled: &DisabledList,
    ) -> Vec<Error> {
        let problems = self.plugins.load(roots, disabled);
        self.menus.changed();
        problems
    }

    pub fn settings_sync(&self) -> &Arc<SettingsSync> {
        &self.settings_sync
    }

    pub fn menus(&self) -> &Arc<Menus> {
        &self.menus
    }

    pub fn projects(&self) -> &Projects {
        &self.projects
    }

    /// Forgets what the core kept for a window that closed.
    pub fn window_closed(&self, window: &str) {
        self.workbench.forget(window);
        // Its unsaved changes are kept before its documents are let go.
        self.hot_exit.flush();
        self.documents.window_closed(window);
        self.language_servers.window_closed(window);
        self.executions.window_closed(window);
        self.debugger.window_closed(window);
        self.windows.remove(window);
        self.search.window_closed(window);
        self.indexing.window_closed(window);
        self.backends.window_closed(window);
        self.notices.window_closed(window);
    }

    pub fn translations(&self) -> &Translations {
        &self.translations
    }

    pub fn workbench(&self) -> &Workbench {
        &self.workbench
    }

    /// A new session for `window` and the methods it serves; `endpoint` is the core's end of
    /// it, for what the core sends unasked.
    pub fn session(&self, window: &str, endpoint: &Endpoint) -> (Session, Router) {
        let id = SESSIONS.fetch_add(1, Ordering::Relaxed) + 1;
        let session = Session::new(
            &format!("desktop-{id}"),
            env!("CARGO_PKG_VERSION"),
            Vec::<String>::new(),
        );
        self.translations.listen(endpoint.clone());
        self.workbench.listen(endpoint.clone());
        self.projects.listen(endpoint.clone());
        self.menus.listen(endpoint.clone());
        self.documents.listen(endpoint.clone());
        self.decorations.listen(endpoint.clone());
        self.language_servers.listen(endpoint.clone());
        self.workspaces.listen(endpoint.clone());
        self.views.listen(endpoint.clone());
        self.themes.listen(endpoint.clone());
        self.icon_themes.listen(endpoint.clone());
        self.file_styles.listen(endpoint.clone());
        let shell = Arc::clone(self.projects.shell());
        self.tasks.listen(window, shell, endpoint.clone());
        self.settings.listen(endpoint.clone());
        self.plugins.listen(endpoint.clone());
        self.ai_chat.listen(endpoint.clone());
        self.ai_agents.listen(endpoint.clone());
        self.ai_acp.listen(endpoint.clone());
        self.windows.register(window, endpoint.clone());
        if let Some(root) = self.projects.shell().project_of(window) {
            let (plugins, workspaces, window) = (
                Arc::clone(&self.plugins),
                Arc::clone(&self.workspaces),
                window.to_string(),
            );
            let started = std::thread::Builder::new()
                .name("project-opened".into())
                .spawn(move || {
                    plugins.project_opened(&window, &root);
                    workspaces.open(&root);
                });
            if let Err(error) = started {
                tracing::warn!(%error, "plugins were not told a project opened");
            }
        }
        (
            session,
            self.router(window)
                .expect("the built-in methods are valid and distinct"),
        )
    }

    fn router(&self, window: &str) -> Result<Router> {
        let mut router = Router::new();
        router.request("app/info", |_params, _context| {
            Ok(serde_json::to_value(AppInfo::current()).unwrap_or(Value::Null))
        })?;
        self.translations.serve(&mut router)?;
        self.workbench.serve(window, &mut router)?;
        self.projects.serve(window, &mut router)?;
        crate::window_projects::serve(&self.projects, window, &mut router)?;
        self.menus.serve(window, &mut router)?;
        self.documents.serve(window, &mut router)?;
        self.hot_exit.serve(window, &mut router)?;
        self.decorations.serve(&mut router)?;
        self.plugins.serve(&mut router)?;
        self.onboarding.serve(&mut router)?;
        self.settings_sync.serve(&mut router)?;
        self.licensing.serve(&mut router)?;
        self.marketplace.serve(&mut router)?;
        self.updater.serve(&mut router)?;
        self.telemetry.serve(&mut router)?;
        crate::ai_providers::serve(&self.ai, &mut router)?;
        crate::ai_egress::serve(&self.ai_egress, &mut router)?;
        crate::ai_personal::serve(&self.ai_egress, &mut router)?;
        crate::ai_extras::serve(&self.ai_egress, self.projects.shell(), &mut router)?;
        crate::ai_context::serve(&self.ai_context, &self.ai_egress, &mut router)?;
        crate::ai_chat::serve(&self.ai_chat, &mut router)?;
        crate::ai_edit::serve(&self.ai_edits, &mut router)?;
        crate::ai_agent::serve(&self.ai_agents, &mut router)?;
        crate::ai_background::serve(&self.ai_background, &mut router)?;
        crate::ai_mcp::serve(&self.ai_mcp, &self.projects, &mut router)?;
        crate::ai_acp::serve(&self.ai_acp, &mut router)?;
        self.downloads.serve(&mut router)?;
        self.grammars.serve(&mut router)?;
        self.languages.serve(&self.file_styles, &mut router)?;
        self.structures.serve(&self.documents, &mut router)?;
        self.formatters.serve(&self.documents, &mut router)?;
        self.inline_completions
            .serve(&self.documents, &mut router)?;
        self.annotators.serve(&self.documents, &mut router)?;
        self.editor_keys.serve(&self.settings, &mut router)?;
        self.file_editors.serve(&mut router)?;
        self.file_types.serve(&mut router)?;
        self.file_texts.serve(&mut router)?;
        self.code_blocks.serve(&mut router)?;
        self.change_trackers.serve(&self.documents, &mut router)?;
        self.accounts.serve(&mut router)?;
        self.markers.serve(&self.documents, &mut router)?;
        self.console_filters
            .serve(window, &self.search, &mut router)?;
        self.new_projects.serve(&mut router)?;
        self.generators.serve(&self.documents, &mut router)?;
        self.templates.serve(&self.documents, &mut router)?;
        self.refactorings.serve(&self.documents, &mut router)?;
        self.project_files.serve(window, &mut router)?;
        self.file_decorations
            .serve(window, Arc::clone(self.projects.shell()), &mut router)?;
        self.language_servers.serve(window, &mut router)?;
        self.executions.serve(window, &mut router)?;
        self.debugger.serve(window, &mut router)?;
        self.visited.serve(window, &mut router)?;
        self.macros.serve(&mut router)?;
        self.find_history.serve(&mut router)?;
        self.workspaces
            .serve(window, self.projects.shell(), &mut router)?;
        self.libraries
            .serve(window, self.projects.shell(), &mut router)?;
        self.themes.serve(&mut router)?;
        self.icon_themes.serve(&mut router)?;
        self.tasks
            .serve(window, self.projects.shell(), &mut router)?;
        self.quit.serve(&mut router)?;
        self.download_consent.serve(&mut router)?;
        self.views.serve(window, &mut router)?;
        self.settings.serve(&mut router)?;
        self.setting_paths.serve(window, &mut router)?;
        self.search.serve(window, &mut router)?;
        self.find_in_files.serve(window, &mut router)?;
        self.inspection.serve(window, &mut router)?;
        self.scratches.serve(&mut router)?;
        self.folder_comparisons.serve(window, &mut router)?;
        self.indexing.serve(window, &mut router)?;
        self.backends.serve(window, &mut router)?;
        self.notices.serve(window, &mut router)?;
        Ok(router)
    }
}

/// What the agent's tools borrow of the IDE: symbols, the problems of open files and change sets
/// applied as refactorings are (undoable).
fn agent_ide(
    documents: &Arc<Documents>,
    decorations: &Arc<Decorations>,
    refactorings: &Arc<Refactorings>,
    (indexing, declared, symbols): (&Arc<Indexing>, &Arc<DeclaredIndexes>, Arc<SymbolSources>),
    structures: &Arc<Structures>,
    translations: &Arc<Translations>,
) -> crate::ai_ide_tools::Ide {
    use crate::ai_ide_tools::{Ide, Problem};
    let text_of = |documents: &Documents, path: &std::path::Path| {
        documents
            .text_of(path)
            .or_else(|| documents.disk_text(path))
    };
    let (docs, index, declared) = (
        Arc::downgrade(documents),
        Arc::downgrade(indexing),
        Arc::downgrade(declared),
    );
    let symbols_of = move |root: &std::path::Path, query: &str, limit: usize| {
        let (Some(documents), Some(indexing), Some(declared)) =
            (docs.upgrade(), index.upgrade(), declared.upgrade())
        else {
            return Vec::new();
        };
        symbols
            .find(&indexing, &declared, root, query, false, limit)
            .into_iter()
            .map(|found| {
                let line = text_of(&documents, &found.path).map_or(1, |text| {
                    crate::symbols::line_column(&text, found.offset as usize).0 + 1
                });
                (
                    found.name,
                    found.path,
                    u32::try_from(line).unwrap_or(u32::MAX),
                )
            })
            .collect()
    };
    let (docs, marks) = (Arc::downgrade(documents), Arc::downgrade(decorations));
    let (parsed, words) = (Arc::downgrade(structures), Arc::downgrade(translations));
    let problems = move |path: &std::path::Path| {
        let (documents, decorations) = (docs.upgrade()?, marks.upgrade()?);
        let (id, _, _) = documents.open_state(path)?;
        let text = documents.text_of(path)?;
        let mut found: Vec<Problem> = decorations
            .get(id)
            .into_iter()
            .flat_map(|layer| layer.diagnostics)
            .map(|diagnostic| Problem {
                line: utf16_line(&text, diagnostic.from),
                severity: serde_json::to_value(diagnostic.severity)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_default(),
                message: diagnostic.message,
                source: diagnostic.source,
            })
            .collect();
        // Those a quick parse finds go to the page with the structure: they are asked for here.
        if let (Some(structures), Some(translations), Some(snapshot)) = (
            parsed.upgrade(),
            words.upgrade(),
            documents.manager().snapshot(id),
        ) && let Ok(structure) = structures.analyze(&snapshot)
        {
            for diagnostic in structure.diagnostics {
                let plugin = diagnostic.plugin.as_ref().or(structure.plugin.as_ref());
                let message = plugin
                    .and_then(|plugin| translations.messages(plugin).remove(&diagnostic.key))
                    .unwrap_or_else(|| diagnostic.key.clone());
                found.push(Problem {
                    line: utf16_line(&text, diagnostic.from),
                    severity: serde_json::to_value(diagnostic.severity)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_string))
                        .unwrap_or_default(),
                    message: with_params(&message, &diagnostic.params),
                    source: None,
                });
            }
        }
        found.sort_by_key(|p| p.line);
        found.dedup_by(|a, b| a.line == b.line && a.message == b.message);
        Some(found)
    };
    let docs = Arc::downgrade(documents);
    let open_files = move || {
        docs.upgrade()
            .map(|documents| {
                documents
                    .open_documents()
                    .into_iter()
                    .filter_map(|open| {
                        let path = std::path::PathBuf::from(&open.path);
                        path.is_absolute().then_some(path)
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let (docs, refactor) = (Arc::downgrade(documents), Arc::clone(refactorings));
    let apply = move |set: devforge_refactor::ChangeSet| {
        let documents = docs
            .upgrade()
            .ok_or_else(|| devforge_base::Error::new("ai.tool-unavailable"))?;
        refactor.apply_kept_elsewhere(&documents, set)
    };
    Ide {
        symbols: Box::new(symbols_of),
        problems: Box::new(problems),
        open_files: Box::new(open_files),
        apply: Box::new(apply),
    }
}

/// The 1-based line of UTF-16 offset `offset` of `text`.
fn utf16_line(text: &str, offset: usize) -> usize {
    let mut units = 0;
    let mut line = 1;
    for c in text.chars() {
        if units >= offset {
            break;
        }
        units += c.len_utf16();
        if c == '\n' {
            line += 1;
        }
    }
    line
}

#[cfg(test)]
#[path = "core_test.rs"]
mod tests;
