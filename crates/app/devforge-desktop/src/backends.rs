//! Plugins' own code behind their UI modules: a capability the platform offers every plugin,
//! knowing nothing of what the plugin does.
//!
//! A UI module calls its plugin's code with `pluginBackend/call` (`{plugin, method, params}`);
//! the plugin is started first if it is not running, and gets the call with where it came from
//! (`{window, project?}`). The plugin's code sends events to its UI modules with `ui/emit`
//! (`{window?, topic, data}`), which reach the pages as `pluginBackend/event`
//! (`{plugin, topic, data}`): in one window, or in all. When a window closes, running plugins
//! get the `platform.window.closed` event (`{window}`) to let go of what they kept for it.
//!
//! A plugin's declarative views may also take their data from the plugin's code: a provider
//! the platform does not offer is asked of the view's own plugin, and the plugin's
//! `view/changed` (`{provider}`) makes those views load again. Its `task/*` notifications run
//! background tasks (see [`crate::tasks`]). Its `extensions/*` requests reach the plugins that
//! contribute to its extension points (see `plugin_extensions.rs`), its `services/*` requests
//! the services of the plugins it depends on (see `plugin_services.rs`), its `settings/*`
//! requests the settings it declared (see `settings.rs`), its `run/start` requests run a
//! configuration of one of its own run configuration types (see `executions.rs`), and its
//! `editor/text` requests (`{path}`) answer the text of the file's open document as the editor
//! holds it, unsaved changes included, or null when the file is not open; `editor/documents`
//! answers the files open in editors (`{paths}`, absolute). With the permission
//! `secrets = ["own"]`, its `secrets/get` (`{name}` → `{value}` or null), `secrets/set`
//! (`{name, value}`) and `secrets/delete` (`{name}`) keep secrets of its own, such as tokens, in
//! the operating system's credential store (`secrets.not-permitted` without the permission).
//! With the permission `accounts = ["credentials"]`, its `accounts/credential` (`{host}`)
//! answers what reaches a host from the user's accounts (see `accounts.rs`).
//! Its `decorations/files` notifications mark files of a project (see `file_decorations.rs`).
//!
//! Only the page's own SDK names the plugin making a call, as with every other call a UI
//! module makes; a plugin's UI module reaches its own plugin's code only.

use std::sync::{Arc, Weak};

use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_process_host::HostHandler;
use devforge_protocol::Router;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::declared_indexes::DeclaredIndexes;
use crate::documents::Documents;
use crate::executions::Executions;
use crate::indexing::Indexing;
use crate::libraries::Libraries;
use crate::plugin_network::PluginNetwork;
use crate::plugin_notices::Notices;
use crate::plugins::Plugins;
use crate::projects::Shell;
use crate::search::Search;
use crate::sessions::{Windows, from_value, to_value};
use crate::settings::SettingsService;
use crate::tasks::Tasks;
use crate::views::{Page, PluginProviders, Views};
use crate::workspace::Workspaces;

/// Sent to pages for what a plugin's code emits.
pub const EVENT: &str = "pluginBackend/event";
/// The event running plugins get when a window closed.
pub const WINDOW_CLOSED: &str = "platform.window.closed";

/// Takes what process plugins send to their UI to the pages.
#[derive(Debug)]
pub struct BackendEvents {
    windows: Arc<Windows>,
    views: Arc<Views>,
    tasks: Arc<Tasks>,
    /// For plugins calling each other (see `plugin_extensions.rs`); weak, as the plugins hold
    /// this.
    plugins: Weak<Plugins>,
    /// For plugins reading from the network (see `plugin_network.rs`).
    network: Option<Arc<PluginNetwork>>,
    /// For plugins reading the editor's text of a file.
    documents: Option<Arc<Documents>>,
    /// For plugins keeping secrets of their own.
    secrets: Option<Arc<dyn devforge_settings::SecretStore>>,
    /// For plugins showing notices (see `plugin_notices.rs`).
    notices: Option<Arc<Notices>>,
    /// For plugins reading project models (see `workspace.rs`).
    workspaces: Option<Arc<Workspaces>>,
    libraries: Option<Arc<Libraries>>,
    /// For plugins reading and writing their settings (see `settings.rs`).
    settings: Option<Arc<SettingsService>>,
    /// For plugins running configurations of their own types (see `executions.rs`).
    executions: Option<Arc<Executions>>,
    /// For plugins listing a project's files (see `search.rs`).
    search: Option<Arc<Search>>,
    /// For plugins reading the indexes they declared (see `declared_indexes.rs`).
    indexes: Option<(Arc<DeclaredIndexes>, Arc<Indexing>)>,
    /// For plugins marking files (see `file_decorations.rs`).
    decorations: Option<Arc<crate::file_decorations::FileDecorations>>,
    /// For plugins whose findings in open files changed (see `file_checkers.rs`).
    checkers: Option<Arc<crate::file_checkers::FileCheckers>>,
    /// For AI provider plugins streaming answers (see `ai_providers.rs`).
    ai: Option<Arc<crate::ai_providers::PluginBackend>>,
}

impl BackendEvents {
    pub fn new(
        windows: Arc<Windows>,
        views: Arc<Views>,
        tasks: Arc<Tasks>,
        plugins: Weak<Plugins>,
    ) -> Self {
        Self {
            windows,
            views,
            tasks,
            plugins,
            network: None,
            documents: None,
            secrets: None,
            notices: None,
            workspaces: None,
            libraries: None,
            settings: None,
            executions: None,
            search: None,
            indexes: None,
            decorations: None,
            checkers: None,
            ai: None,
        }
    }

    /// Lets plugins mark files with `decorations/files`.
    #[must_use]
    pub fn with_decorations(
        mut self,
        decorations: Arc<crate::file_decorations::FileDecorations>,
    ) -> Self {
        self.decorations = Some(decorations);
        self
    }

    /// Lets plugins have open files checked again with `files/check`.
    #[must_use]
    pub fn with_checkers(mut self, checkers: Arc<crate::file_checkers::FileCheckers>) -> Self {
        self.checkers = Some(checkers);
        self
    }

    /// Lets plugins read the indexes they declared with `index/get` and `index/keys`.
    #[must_use]
    pub fn with_indexes(mut self, declared: Arc<DeclaredIndexes>, indexing: Arc<Indexing>) -> Self {
        self.indexes = Some((declared, indexing));
        self
    }

    /// Lets plugins read and write their own settings with `settings/get` and `settings/set`.
    #[must_use]
    pub fn with_settings(mut self, settings: Arc<SettingsService>) -> Self {
        self.settings = Some(settings);
        self
    }

    /// Lets plugins run configurations of their own types with `run/start`.
    #[must_use]
    pub fn with_executions(mut self, executions: Arc<Executions>) -> Self {
        self.executions = Some(executions);
        self
    }

    /// Lets plugins find a project's files by name with `project/files`.
    #[must_use]
    pub fn with_search(mut self, search: Arc<Search>) -> Self {
        self.search = Some(search);
        self
    }

    /// Lets plugins show notices with `ui/notice`.
    #[must_use]
    pub fn with_notices(mut self, notices: Arc<Notices>) -> Self {
        self.notices = Some(notices);
        self
    }

    /// Lets plugins read project models with `workspace/get`.
    #[must_use]
    pub fn with_workspaces(mut self, workspaces: Arc<Workspaces>) -> Self {
        self.workspaces = Some(workspaces);
        self
    }

    /// Lets plugins list what a project's libraries hold with `project/libraries`.
    #[must_use]
    pub fn with_libraries(mut self, libraries: Arc<Libraries>) -> Self {
        self.libraries = Some(libraries);
        self
    }

    /// Lets plugins read the editor's text of a file with `editor/text`.
    #[must_use]
    pub fn with_documents(mut self, documents: Arc<Documents>) -> Self {
        self.documents = Some(documents);
        self
    }

    /// Lets plugins keep secrets of their own with `secrets/*`.
    #[must_use]
    pub fn with_secrets(mut self, secrets: Arc<dyn devforge_settings::SecretStore>) -> Self {
        self.secrets = Some(secrets);
        self
    }

    /// Lets AI provider plugins stream answers with `ai/delta`.
    #[must_use]
    pub fn with_ai(mut self, ai: Arc<crate::ai_providers::PluginBackend>) -> Self {
        self.ai = Some(ai);
        self
    }

    /// Lets plugins read from the network with `net/fetch`.
    #[must_use]
    pub fn with_network(mut self, network: Arc<PluginNetwork>) -> Self {
        self.network = Some(network);
        self
    }
}

#[derive(Debug, Deserialize)]
struct ViewChanged {
    provider: String,
}

#[derive(Debug, Deserialize)]
struct Emitted {
    #[serde(default)]
    window: Option<String>,
    topic: String,
    #[serde(default)]
    data: Value,
}

impl BackendEvents {
    /// Asks the user which of a plugin's components may be downloaded; what is here already may.
    fn allow(&self, plugins: &Plugins, plugin: &PluginId, params: &Value) -> Result<Value> {
        let not_found = || Error::new("process.rpc.method-not-found").with("method", "net/allow");
        let network = self.network.as_ref().ok_or_else(not_found)?;
        let consent = network.consent().ok_or_else(not_found)?;
        let listed = params["components"].as_array();
        let listed = listed.map(Vec::as_slice).unwrap_or_default();
        let mut allowed = vec![true; listed.len()];
        let (mut open, mut places) = (Vec::new(), Vec::new());
        for (at, raw) in listed.iter().enumerate() {
            let about: crate::download_consent::Component =
                crate::sessions::from_value(raw.clone())?;
            let owner = crate::plugin_network::granted_to(plugin, raw)?;
            if &owner != plugin && !plugins.contributes_to(plugin, &owner) {
                return Err(Error::new("net.not-contributor")
                    .with("plugin", plugin.as_str())
                    .with("contributor", owner.as_str()));
            }
            let record = plugins
                .registry()
                .get(&owner)
                .ok_or_else(|| Error::new("plugin.not-found").with("plugin", owner.as_str()))?;
            let component = if let Some(id) = raw["resource"].as_str() {
                let resources = plugins.resources().ok_or_else(not_found)?;
                let (component, here) = resources.component(&record.manifest, id, about)?;
                if here {
                    continue;
                }
                component
            } else {
                for url in &about.urls {
                    network.check(&owner, &record.manifest.permissions.network, url)?;
                }
                about
            };
            open.push(component);
            places.push(at);
        }
        if !open.is_empty() {
            let waiting = |names: &str| {
                if let Some(task) = params["task"].as_str() {
                    let asking = crate::downloads::ASKING;
                    self.tasks
                        .say(plugin, task, asking, &[("name", names.into())]);
                }
            };
            let answers = consent.ask(plugin, open, &CancellationToken::new(), &waiting)?;
            for (at, answer) in places.into_iter().zip(answers) {
                allowed[at] = answer;
            }
        }
        Ok(serde_json::json!({ "allowed": allowed }))
    }
}

impl HostHandler for BackendEvents {
    fn request(&self, plugin: &PluginId, method: &str, params: Value) -> Result<Value> {
        let not_found = || Error::new("process.rpc.method-not-found").with("method", method);
        let plugins = self
            .plugins
            .upgrade()
            .ok_or_else(|| Error::new("plugins.not-loaded"))?;
        if method.starts_with("extensions/") {
            return plugins.extension_request(plugin, method, params);
        }
        if method.starts_with("services/") {
            return plugins.service_request(plugin, method, params);
        }
        if matches!(
            method,
            "language/configure" | "language/start" | "language/execute" | "language/request"
        ) {
            let servers = plugins.language_servers().ok_or_else(not_found)?;
            return servers.plugin_request(plugin, method, params);
        }
        // The version of the core another computer needs.
        if method == "remote/version" {
            return Ok(serde_json::json!({ "version": env!("CARGO_PKG_VERSION") }));
        }
        if method == "remote/open" {
            return plugins.show_remote(params);
        }
        if method == "resources/ensure" {
            let resources = plugins.resources().ok_or_else(not_found)?;
            // A resource of a plugin contributing to one of the caller's extension points.
            let owner = crate::plugin_network::granted_to(plugin, &params)?;
            if &owner != plugin && !plugins.contributes_to(plugin, &owner) {
                return Err(
                    Error::new("plugin.resource.not-contributor").with("plugin", owner.as_str())
                );
            }
            let record = plugins
                .registry()
                .get(&owner)
                .ok_or_else(|| Error::new("plugin.not-found").with("plugin", owner.as_str()))?;
            return resources.ensure(&owner, &record.manifest, plugin, params);
        }
        if method == "net/allow" {
            return self.allow(&plugins, plugin, &params);
        }
        if matches!(method, "secrets/get" | "secrets/set" | "secrets/delete") {
            #[derive(Deserialize)]
            struct Args {
                name: String,
                #[serde(default)]
                value: Option<String>,
            }
            let secrets = self.secrets.as_ref().ok_or_else(not_found)?;
            let permitted = plugins.registry().get(plugin).is_some_and(|record| {
                record
                    .manifest
                    .permissions
                    .secrets
                    .iter()
                    .any(|s| s == "own")
            });
            if !permitted {
                return Err(Error::new("secrets.not-permitted").with("plugin", plugin.as_str()));
            }
            let Args { name, value } = from_value(params)?;
            let key = devforge_settings::SecretKey::new(plugin, &name)?;
            return match method {
                "secrets/get" => Ok(secrets
                    .get(&key)?
                    .map_or(Value::Null, |value| serde_json::json!({ "value": value }))),
                "secrets/set" => {
                    let value = value.ok_or_else(|| Error::new("secrets.value-missing"))?;
                    secrets.set(&key, &value).map(|()| Value::Null)
                }
                _ => secrets.delete(&key).map(|()| Value::Null),
            };
        }
        if method == "accounts/credential" {
            let permitted = plugins.registry().get(plugin).is_some_and(|record| {
                record
                    .manifest
                    .permissions
                    .accounts
                    .iter()
                    .any(|entry| entry == "credentials")
            });
            if !permitted {
                return Err(Error::new("accounts.not-permitted").with("plugin", plugin.as_str()));
            }
            return plugins.accounts().plugin_request(params);
        }
        if method == "ai/complete" {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Args {
                #[serde(default)]
                workspace: Option<std::path::PathBuf>,
                path: std::path::PathBuf,
                prefix: String,
                suffix: String,
                #[serde(default)]
                max_tokens: Option<u32>,
                #[serde(default)]
                stop: Vec<String>,
                #[serde(default)]
                context: Vec<ContextFile>,
            }
            #[derive(Deserialize)]
            struct ContextFile {
                path: std::path::PathBuf,
                text: String,
            }
            let permitted = plugins.registry().get(plugin).is_some_and(|record| {
                record
                    .manifest
                    .permissions
                    .ai
                    .iter()
                    .any(|entry| entry == "complete")
            });
            if !permitted {
                return Err(Error::new("ai.not-permitted").with("plugin", plugin.as_str()));
            }
            let edits = plugins.ai_edits().ok_or_else(not_found)?;
            let args: Args = from_value(params)?;
            let text = edits.fill(
                args.workspace.as_deref(),
                &args.path,
                args.prefix,
                args.suffix,
                args.context.into_iter().map(|c| (c.path, c.text)).collect(),
                args.max_tokens.unwrap_or(256).clamp(1, 2048),
                args.stop,
                &devforge_base::CancellationToken::new(),
            )?;
            return Ok(text.map_or(Value::Null, |text| serde_json::json!({ "text": text })));
        }
        if method == "ai/ask" {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Args {
                #[serde(default)]
                workspace: Option<std::path::PathBuf>,
                path: std::path::PathBuf,
                system: String,
                prompt: String,
                #[serde(default)]
                max_tokens: Option<u32>,
                #[serde(default)]
                files: Vec<std::path::PathBuf>,
            }
            let permitted = plugins.registry().get(plugin).is_some_and(|record| {
                record
                    .manifest
                    .permissions
                    .ai
                    .iter()
                    .any(|entry| entry == "ask")
            });
            if !permitted {
                return Err(Error::new("ai.not-permitted").with("plugin", plugin.as_str()));
            }
            let edits = plugins.ai_edits().ok_or_else(not_found)?;
            let args: Args = from_value(params)?;
            let id = format!("plugin:{}:{}", plugin.as_str(), args.path.display());
            let text = edits.ask_for_plugin(
                &id,
                args.workspace.as_deref(),
                &args.path,
                &args.system,
                args.prompt,
                args.max_tokens.unwrap_or(1024).clamp(1, 8192),
                &args.files,
            )?;
            return Ok(text.map_or(Value::Null, |text| serde_json::json!({ "text": text })));
        }
        if method == "ai/organization" {
            #[derive(Deserialize)]
            struct Args {
                policy: Option<devforge_ai::Layer>,
            }
            let permitted = plugins.registry().get(plugin).is_some_and(|record| {
                record
                    .manifest
                    .permissions
                    .ai
                    .iter()
                    .any(|entry| entry == "organization")
            });
            if !permitted {
                return Err(Error::new("ai.not-permitted").with("plugin", plugin.as_str()));
            }
            let args: Args = from_value(params)?;
            let agents = plugins.ai_agents().ok_or_else(not_found)?;
            agents.egress().set_organization(args.policy);
            return Ok(Value::Null);
        }
        if matches!(method, "ai/agentStart" | "ai/agentStatus" | "ai/agentStop") {
            return agent_request(&plugins, plugin, method, params);
        }
        if method == "ai/ignored" {
            #[derive(Deserialize)]
            struct Args {
                workspace: std::path::PathBuf,
                paths: Vec<String>,
            }
            let args: Args = from_value(params)?;
            let ignore = crate::ai_egress::Egress::ignore(&args.workspace);
            let ignored: Vec<&String> = args
                .paths
                .iter()
                .filter(|path| crate::ai_paths::kept_home(&ignore, &args.workspace, path))
                .collect();
            return Ok(serde_json::json!({ "ignored": ignored }));
        }
        if method == "ai/searchMeaning" {
            #[derive(Deserialize)]
            struct Args {
                workspace: std::path::PathBuf,
                query: String,
                limit: usize,
            }
            let meaning = plugins.ai_meaning().ok_or_else(not_found)?;
            let args: Args = from_value(params)?;
            let found = meaning.search(
                &args.workspace,
                &args.query,
                args.limit.clamp(1, 50),
                crate::ai_meaning::PLUGIN_TIME,
                &devforge_base::CancellationToken::new(),
                &|_, _| {},
            )?;
            return to_value(&found);
        }
        if matches!(method, "ai/tools" | "ai/callTool") {
            #[derive(Deserialize)]
            struct Args {
                workspace: std::path::PathBuf,
                #[serde(default)]
                name: String,
                #[serde(default)]
                input: Value,
            }
            let permitted = plugins.registry().get(plugin).is_some_and(|record| {
                record
                    .manifest
                    .permissions
                    .ai
                    .iter()
                    .any(|entry| entry == "tools")
            });
            if !permitted {
                return Err(Error::new("ai.not-permitted").with("plugin", plugin.as_str()));
            }
            let agents = plugins.ai_agents().ok_or_else(not_found)?;
            let args: Args = from_value(params)?;
            if method == "ai/tools" {
                let tools: Vec<Value> = agents
                    .external_tools(&args.workspace)?
                    .into_iter()
                    .map(|spec| {
                        serde_json::json!({
                            "name": spec.def.name,
                            "description": spec.def.description,
                            "inputSchema": spec.def.input_schema,
                        })
                    })
                    .collect();
                return Ok(serde_json::json!({ "tools": tools }));
            }
            let answer = agents.call_external(
                &args.workspace,
                &args.name,
                &args.input,
                &devforge_base::CancellationToken::new(),
            )?;
            return Ok(serde_json::json!({ "text": answer.text, "files": answer.files }));
        }
        if method == "editor/documents" {
            let documents = self.documents.as_ref().ok_or_else(not_found)?;
            let open: Vec<String> = documents
                .open_documents()
                .into_iter()
                .map(|open| open.path)
                .filter(|path| std::path::Path::new(path).is_absolute())
                .collect();
            return Ok(serde_json::json!({ "paths": open }));
        }
        if method == "editor/text" {
            #[derive(Deserialize)]
            struct Args {
                path: std::path::PathBuf,
            }
            let documents = self.documents.as_ref().ok_or_else(not_found)?;
            let Args { path } = from_value(params)?;
            return Ok(documents
                .text_of(&path)
                .map_or(Value::Null, |text| serde_json::json!({ "text": text })));
        }
        if matches!(method, "settings/get" | "settings/set") {
            let settings = self.settings.as_ref().ok_or_else(not_found)?;
            return settings.plugin_request(plugin, method, params);
        }
        if method == "project/files" {
            #[derive(Deserialize)]
            struct Args {
                window: String,
                names: Vec<String>,
            }
            let search = self.search.as_ref().ok_or_else(not_found)?;
            let Args { window, names } = from_value(params)?;
            let (root, files) = search
                .project_files(&window)
                .ok_or_else(|| Error::new("search.project.none"))?;
            let asked = |name: &str| names.iter().any(|n| n.eq_ignore_ascii_case(name));
            let paths: Vec<std::path::PathBuf> = files
                .iter()
                .filter(|(_, name)| asked(name))
                .map(|(path, _)| root.join(path))
                .collect();
            return Ok(serde_json::json!({ "paths": paths }));
        }
        if method == "project/libraries" {
            let libraries = self.libraries.as_ref().ok_or_else(not_found)?;
            return libraries.plugin_request(params);
        }
        if method == "project/librariesChanged" {
            let libraries = self.libraries.as_ref().ok_or_else(not_found)?;
            return libraries.plugin_changed(params);
        }
        if method == "project/leftOut" {
            #[derive(Deserialize)]
            struct Args {
                project: std::path::PathBuf,
                paths: Vec<std::path::PathBuf>,
            }
            let Args { project, mut paths } = from_value(params)?;
            paths.retain(|path| crate::own_files::is_left_out(&project, path));
            return Ok(serde_json::json!({ "paths": paths }));
        }
        if matches!(
            method,
            "run/start" | "run/running" | "run/places" | "run/here"
        ) {
            let executions = self.executions.as_ref().ok_or_else(not_found)?;
            return executions.plugin_request(plugin, method, params);
        }
        if matches!(
            method,
            "index/get" | "index/keys" | "index/shared/locate" | "index/shared/mount"
        ) {
            let (declared, indexing) = self.indexes.as_ref().ok_or_else(not_found)?;
            return declared.plugin_request(indexing, plugin, method, params);
        }
        if method.starts_with("workspace/") {
            let workspaces = self.workspaces.as_ref().ok_or_else(not_found)?;
            return workspaces.plugin_request(plugin, method, params);
        }
        if matches!(
            method,
            "net/fetch" | "net/download" | "net/request" | "net/stream"
        ) {
            let network = self.network.as_ref().ok_or_else(not_found)?;
            let granted = crate::plugin_network::granted_to(plugin, &params)?;
            if &granted != plugin && !plugins.contributes_to(plugin, &granted) {
                return Err(Error::new("net.not-contributor")
                    .with("plugin", plugin.as_str())
                    .with("contributor", granted.as_str()));
            }
            let record = plugins.registry().get(&granted);
            let grants = record
                .as_ref()
                .map(|record| record.manifest.permissions.network.clone())
                .unwrap_or_default();
            // A provider of models reaches only the hosts the AI policy allows (a private
            // gateway), whatever it was granted.
            let provider = record.as_ref().is_some_and(|record| {
                record
                    .manifest
                    .extensions
                    .contains_key(crate::ai_providers::AI_PROVIDER_POINT)
            });
            if provider
                && let Some(agents) = plugins.ai_agents()
                && let Some(hosts) = agents.egress().policy(None)?.hosts
            {
                let url = params["url"].as_str().unwrap_or_default();
                network.check(&granted, &hosts, url).map_err(|error| {
                    if error.code() == "net.denied" {
                        Error::new("ai.host-not-allowed")
                            .with("plugin", granted.as_str())
                            .with("url", url)
                    } else {
                        error
                    }
                })?;
            }
            if method == "net/download" {
                let data = plugins.data_dir(plugin);
                return network.download(plugin, &grants, data.as_deref(), params);
            }
            if method == "net/request" {
                return network.request(plugin, &grants, params);
            }
            if method == "net/stream" {
                let tell = |event: Value| {
                    plugins.send_event(plugin, crate::plugin_network::STREAMED, &event);
                };
                return network.stream(plugin, &grants, params, &tell);
            }
            return network.fetch(plugin, &grants, params);
        }
        Err(not_found())
    }

    fn notification(&self, plugin: &PluginId, method: &str, params: Value) {
        if method == "services/note" {
            if let Some(plugins) = self.plugins.upgrade()
                && let Err(error) = plugins.service_note(plugin, params)
            {
                tracing::warn!(%plugin, %error, "a plugin's service note was dropped");
            }
            return;
        }
        if method.starts_with("task/") {
            self.tasks.plugin_notification(plugin, method, params);
            return;
        }
        if method == crate::ai_providers::DELTA {
            if let Some(ai) = &self.ai {
                ai.note(plugin, params);
            }
            return;
        }
        if method == "net/cancel" {
            if let Some(network) = &self.network {
                network.cancel_stream(plugin, params);
            }
            return;
        }
        if let Some(notices) = &self.notices
            && matches!(method, "ui/notice" | "ui/clearNotice")
        {
            notices.plugin_notification(plugin, method, params);
            return;
        }
        if method == crate::structure::REFRESH {
            // A structure provider learned something that changes its answers (a schema it
            // loaded): the pages showing its structure ask again.
            self.windows
                .notify_all(crate::structure::STALE, json!({ "plugin": plugin }));
            return;
        }
        if method == crate::file_checkers::RECHECK {
            if let Some(checkers) = &self.checkers {
                checkers.check_again(plugin);
            }
            return;
        }
        if method == crate::file_decorations::SET {
            if let Some(decorations) = &self.decorations
                && let Err(error) = decorations.set(plugin, params)
            {
                tracing::warn!(%plugin, %error, "a plugin's file marks were dropped");
            }
            return;
        }
        if method == "view/changed" {
            match serde_json::from_value::<ViewChanged>(params) {
                Ok(changed) => self
                    .views
                    .plugin_provider_changed(plugin, &changed.provider),
                Err(_) => tracing::warn!(%plugin, "a plugin sent a malformed view change"),
            }
            return;
        }
        if method != "ui/emit" {
            return;
        }
        let Ok(emitted) = serde_json::from_value::<Emitted>(params) else {
            tracing::warn!(%plugin, "a plugin emitted a malformed event");
            return;
        };
        let event = json!({ "plugin": plugin, "topic": emitted.topic, "data": emitted.data });
        match emitted.window {
            Some(window) => {
                self.windows.notify(&window, EVENT, event);
            }
            None => self.windows.notify_all(EVENT, event),
        }
    }
}

#[derive(Debug, Deserialize)]
struct CallParams {
    plugin: PluginId,
    method: String,
    #[serde(default)]
    params: Value,
}

/// Calls from UI modules to their plugins' code.
#[derive(Debug)]
pub struct Backends {
    plugins: Arc<Plugins>,
    shell: Arc<dyn Shell>,
}

impl Backends {
    pub fn new(plugins: Arc<Plugins>, shell: Arc<dyn Shell>) -> Self {
        Self { plugins, shell }
    }

    /// Where a call from `window` comes from, as the plugin sees it.
    fn caller(&self, window: &str) -> Value {
        json!({
            "window": window,
            "project": self.shell.project_of(window).map(|dir| dir.display().to_string()),
        })
    }

    /// Calls `method` of `plugin`'s code for its UI module in `window`.
    pub fn call(
        &self,
        window: &str,
        plugin: &PluginId,
        method: &str,
        params: &Value,
    ) -> Result<Value> {
        self.plugins
            .ui_request(plugin, &self.caller(window), method, params)
    }

    /// One page of `plugin`'s own view data `provider` for its view in `window`.
    #[allow(clippy::too_many_arguments)]
    pub fn view_page(
        &self,
        plugin: &PluginId,
        window: &str,
        provider: &str,
        parent: Option<&str>,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page> {
        let request = json!({ "parent": parent, "query": query, "offset": offset, "limit": limit });
        let page = self
            .plugins
            .view_page(plugin, &self.caller(window), provider, &request)?;
        serde_json::from_value(page).map_err(|e| {
            Error::new("view.provider.invalid")
                .with("plugin", plugin.as_str())
                .with("provider", provider)
                .with("reason", e.to_string())
        })
    }

    /// Tells running plugins that `window` closed.
    pub fn window_closed(&self, window: &str) {
        self.plugins
            .broadcast(WINDOW_CLOSED, &json!({ "window": window }));
    }

    /// Adds `pluginBackend/call` of the session of `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("pluginBackend/call", move |params, _| {
            let p: CallParams = from_value(params)?;
            this.call(&label, &p.plugin, &p.method, &p.params)
        })?;
        Ok(())
    }
}

/// Views' providers served by their plugins' code.
#[derive(Debug)]
pub struct BackendProviders(pub Arc<Backends>);

impl PluginProviders for BackendProviders {
    fn page(
        &self,
        plugin: &PluginId,
        window: &str,
        provider: &str,
        parent: Option<&str>,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page> {
        self.0
            .view_page(plugin, window, provider, parent, query, offset, limit)
    }
}

/// `workspace` as the file system names it, when it lies inside `data` (a plugin's own data
/// folder) and is not that folder itself. Errors: `ai.workspace-not-own` (`workspace`).
pub fn own_folder(
    data: Option<&std::path::Path>,
    workspace: &std::path::Path,
) -> Result<std::path::PathBuf> {
    let refused =
        || Error::new("ai.workspace-not-own").with("workspace", workspace.display().to_string());
    let data = devforge_base::path::canonical(data.ok_or_else(refused)?).map_err(|_| refused())?;
    let folder = devforge_base::path::canonical(workspace).map_err(|_| refused())?;
    if folder == data || !folder.starts_with(&data) {
        return Err(refused());
    }
    Ok(folder)
}

/// The agent requests of plugin `plugin` (`ai = ["agent"]`): runs in folders under the plugin's own data folder (a worktree it made), their state, and stopping them.
/// Errors: `ai.not-permitted`, `ai.workspace-not-own` (`workspace`), and the agent's own.
fn agent_request(
    plugins: &Plugins,
    plugin: &PluginId,
    method: &str,
    params: Value,
) -> Result<Value> {
    #[derive(Deserialize)]
    struct Start {
        workspace: std::path::PathBuf,
        text: String,
        #[serde(default)]
        mode: Option<devforge_ai::AgentMode>,
        #[serde(default)]
        options: Option<Options>,
    }
    /// What the user chose with the task, as the page told the plugin.
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Options {
        mode: Option<devforge_ai::AgentMode>,
        route: Option<devforge_ai::Route>,
        mentions: Vec<crate::ai_context::Mention>,
        items: Vec<devforge_ai::context::ContextItem>,
        images: Vec<devforge_ai::Picture>,
    }
    #[derive(Deserialize)]
    struct Session {
        session: i64,
    }
    let permitted = plugins.registry().get(plugin).is_some_and(|record| {
        record
            .manifest
            .permissions
            .ai
            .iter()
            .any(|entry| entry == "agent")
    });
    if !permitted {
        return Err(Error::new("ai.not-permitted").with("plugin", plugin.as_str()));
    }
    let agents = plugins
        .ai_agents()
        .ok_or_else(|| Error::new("ai.not-configured"))?;
    let own =
        |workspace: &std::path::Path| own_folder(plugins.data_dir(plugin).as_deref(), workspace);
    match method {
        "ai/agentStart" => {
            let args: Start = from_value(params)?;
            let workspace = own(&args.workspace)?;
            let options = args.options.unwrap_or_default();
            agents.start(crate::ai_agent::Task {
                session: None,
                workspace,
                text: args.text,
                mode: Some(
                    args.mode
                        .or(options.mode)
                        .unwrap_or(devforge_ai::AgentMode::Auto),
                ),
                mentions: options.mentions,
                items: options.items,
                route: options.route,
                instead: None,
                images: options.images,
                apart: true,
                goal: None,
            })
        }
        _ => {
            let args: Session = from_value(params)?;
            let status = agents.status(args.session)?;
            let workspace = status["workspace"].as_str().unwrap_or_default();
            own(std::path::Path::new(workspace))?;
            if method == "ai/agentStop" {
                agents.cancel(args.session);
                return Ok(Value::Null);
            }
            Ok(status)
        }
    }
}

#[cfg(test)]
#[path = "backends_test.rs"]
mod tests;
