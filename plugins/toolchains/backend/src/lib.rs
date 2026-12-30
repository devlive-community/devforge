//! The toolchains plugin's code: the JDKs, build tools and runtimes known on this machine, and
//! which one a project gets.
//!
//! The registry lives in the plugin's own data folder (`DEVFORGE_PLUGIN_DATA`), in
//! `toolchains.db`. The plugin's UI modules reach it through these requests:
//!
//! - `toolchains/list {kind?}` → `[Entry]`, each toolchain with `missing` and `default`;
//! - `toolchains/get {id}` → `Toolchain` or `null`;
//! - `toolchains/add {toolchain}` → `{id, updated, replaced}`;
//! - `toolchains/addFolder {kind, dir}` → the same, for a folder the user chose, which a provider
//!   of `kind` recognizes;
//! - `toolchains/remove {id}`, `toolchains/setDefault {id}`;
//! - `toolchains/find {requirement}` → the best `Toolchain` for it on this machine, or `null`;
//! - `toolchains/providers` → `[{plugin, id, kind, product?, downloads}]`, the providers whose code
//!   can be called; `downloads` is false for one that says it has none (`downloads = false`);
//! - `toolchains/detect {kind?}` → asks every provider (of `kind`) what it finds on this machine
//!   and records it: `{found, added, updated, problems: [{plugin, id?, error: {code, params}}]}`;
//! - `toolchains/remoteOptions {kind}` → what each provider of `kind` offers for download, to
//!   choose from: `{providers: [{plugin, id, options}], problems}`;
//! - `toolchains/listRemote {kind, query?}` → the packages the providers of `kind` offer for the
//!   provider's `query`: `{packages: [{provider: {plugin, id}, ..}], problems}`;
//! - `toolchains/resolve {provider: {plugin, id?}, package}` → where that provider downloads
//!   `package` from and how it is checked;
//! - `toolchains/install {kind, provider, package, name?, size?, dir?}` → `{task}`: installs the
//!   package in the background (see [`install`]) as a cancellable task, into `dir` or
//!   `~/.devforge/toolchains/<kind>`, and records it; `name` is what the task shows;
//! - `toolchains/choices` → `{project, choices: {<kind>: {chosen, used}}, kinds}`: the ids of the
//!   toolchains the user chose for the caller's project and of those it uses, and the kinds it
//!   has to do with, by its files; `project` is null without one;
//! - `toolchains/choose {kind, id}`: the caller's project uses toolchain `id`, none for what it
//!   asks for; kept in the project's `.devforge/toolchains.toml` (see [`project_file`]);
//! - `toolchains/kinds` → `{project, kinds: [{kind, product, files, own}]}`: every kind there is a
//!   provider of, first those the caller's project has to do with (`own`);
//! - `toolchains/status {kind}` → `{used: {id?, version, reason}?, toolchains: [Entry]}`: what the
//!   caller's project uses of `kind` and why (see [`status`]);
//! - `toolchains/project` → `{project, toolchains: [Outcome]}`: the toolchains the caller's
//!   project asks for and gets (see [`project`]).
//!
//! Other plugins reach the registry through the service [`REGISTRY_INTERFACE`] (implementation
//! [`REGISTRY_IMPLEMENTATION`]), which only reads it:
//!
//! - `list {kind?}` → `[Entry]`, as `toolchains/list`;
//! - `chosen {project, kind}` → the `Toolchain` of `kind` the user chose for the project, or
//!   `null`;
//! - `bound {project, kind}` → the `Toolchain` of `kind` the project at `project` was given, or
//!   `null`; right after the project opened it answers once the project's first check is done.
//!
//! A plugin that asked `chosen` or `bound` is sent the note `{project, kind}` when a project uses
//! another toolchain, for what it runs meanwhile, such as a language server, to follow.
//!
//! Projects that open are checked in the background, and a window whose project needs a
//! toolchain this machine lacks gets a notice offering a download (see [`watch`]).
//!
//! Providers are other plugins: they contribute to [`PROVIDER_POINT`] an extension with code
//! (`impl`), the `kind` it provides and optionally its `product` name, and answer `detect` with
//! `{toolchains: [Toolchain]}`, `requirements` (`{project}`) with what a project asks for
//! (`requirements`) and the version it gets without that (`own`),
//! `remoteOptions`, `listRemote` (with the query) with `{packages}`, `resolve` (`{id}`), and
//! `verify` (`{dir}`) with `{toolchain}` for a folder it was unpacked to.
//! What their options, queries and packages hold is theirs to define. A `resolve` that answers
//! `{run: {program, args, env}}` has a package manager install the package.
//!
//! Every change is announced to the plugin's UI modules in all windows as
//! [`CHANGED`] (`{kind}`). Errors: those of [`model`] and [`registry`], and
//! `toolchains.no-data` when the IDE gave the plugin no data folder, `toolchains.no-home` when
//! there is no user folder to install into, `toolchains.no-project` when the caller's window
//! shows no project, `toolchains.project-file-invalid` (`file`, `reason`) for a team file that
//! does not read.

pub mod install;
pub mod model;
pub mod project;
pub mod project_file;
pub mod registry;
pub mod status;
pub mod watch;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_process_sdk::{
    Cx, DownloadRequest, Host, NOTICE_ACTION, NOTICE_DISMISSED, PROJECT_OPENED, Plugin,
    PluginMutex, PluginRwLock, Reply, ServiceCall, TASK_CANCELLED, Task, UiCaller,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::model::{
    Arch, Toolchain, ToolchainId, ToolchainKind, ToolchainRequirement, ToolchainSource,
};
use crate::registry::Registry;
use crate::watch::Watch;

/// The topic the plugin's UI modules get when toolchains change (`{kind}`).
pub const CHANGED: &str = "toolchains.changed";
/// The extension point toolchain providers contribute to.
pub const PROVIDER_POINT: &str = "org.devlive.devforge.toolchains.provider";
/// The event running plugins get when a window closed (`{window}`).
pub const WINDOW_CLOSED: &str = "platform.window.closed";
/// The registry's file in the plugin's data folder.
pub const DATABASE: &str = "toolchains.db";
/// The service other plugins read the registry through.
pub const REGISTRY_INTERFACE: &str = "devforge:toolchains/registry@1.0.0";
/// The implementation of [`REGISTRY_INTERFACE`].
pub const REGISTRY_IMPLEMENTATION: &str = "registry";

/// How long `bound` waits for the first check of a project; less than its callers wait.
const FIRST_CHECK: Duration = Duration::from_secs(8);

/// The toolchains plugin as the IDE runs it; calls run at the same time.
#[derive(Debug, Default)]
pub struct ToolchainsPlugin {
    data: Option<PathBuf>,
    /// Opened on first use; closed when the plugin is deactivated.
    registry: PluginRwLock<Option<Arc<Registry>>>,
    /// Installs running in the background, by task key: set when the user cancels.
    installs: Arc<PluginMutex<HashMap<String, Arc<AtomicBool>>>>,
    next_install: AtomicU64,
    /// The open projects and their notices.
    watch: Watch,
}

#[derive(Debug, Deserialize)]
struct KindParams {
    #[serde(default)]
    kind: Option<ToolchainKind>,
}

#[derive(Debug, Deserialize)]
struct StatusParams {
    kind: ToolchainKind,
}

#[derive(Debug, Deserialize)]
struct ChooseParams {
    kind: ToolchainKind,
    #[serde(default)]
    id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct BoundParams {
    project: String,
    kind: ToolchainKind,
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: String,
}

#[derive(Debug, Deserialize)]
struct AddParams {
    toolchain: Toolchain,
}

#[derive(Debug, Deserialize)]
struct FolderParams {
    kind: ToolchainKind,
    dir: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Detected {
    toolchains: Vec<Value>,
}

/// What the providers answered, each with who it was (`{plugin, id}`), and the problems the
/// others had.
type Asked = (Vec<(Value, Value)>, Vec<Value>);

/// What `toolchains/detect` did.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Detection {
    found: usize,
    added: usize,
    updated: usize,
    problems: Vec<Value>,
}

#[derive(Debug, Deserialize)]
struct RemoteParams {
    kind: ToolchainKind,
    #[serde(default)]
    query: Value,
}

#[derive(Debug, Clone, Deserialize)]
struct ProviderRef {
    plugin: String,
    #[serde(default)]
    id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ResolveParams {
    provider: ProviderRef,
    package: String,
}

#[derive(Debug, Deserialize)]
struct InstallParams {
    kind: ToolchainKind,
    provider: ProviderRef,
    package: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    dir: Option<PathBuf>,
}

/// An install's way to its provider and the IDE.
struct HostSteps {
    host: Host,
    provider: ProviderRef,
    package: String,
    task: Task,
    cancelled: Arc<AtomicBool>,
}

impl install::Steps for HostSteps {
    fn resolve(&self) -> Result<Value> {
        self.call("resolve", json!({ "id": self.package }))
    }

    fn fetch_text(&self, url: &str) -> Result<String> {
        self.host
            .fetch_on_behalf(url, None, Some(&self.provider.plugin))
            .map(|read| read.text)
    }

    fn download(
        &self,
        url: &str,
        path: &str,
        digest: &install::Digest,
        size: Option<u64>,
    ) -> Result<PathBuf> {
        let done = self.host.download(&DownloadRequest {
            url: url.to_string(),
            path: path.to_string(),
            checksum: Some(json!({ "algorithm": digest.algorithm, "value": digest.value })),
            size,
            task: Some(self.task.key().to_string()),
            on_behalf_of: Some(self.provider.plugin.clone()),
            // The user picked this SDK to install.
            asked: true,
            ..DownloadRequest::default()
        })?;
        let _ = self
            .task
            .log("info", &format!("{} ({} bytes)", done.url, done.size));
        Ok(PathBuf::from(done.path))
    }

    fn verify(&self, dir: &Path) -> Result<Value> {
        self.call("verify", json!({ "dir": dir }))
    }

    fn step(&self, key: &str) {
        let _ = self.task.progress(None, Some(key));
    }

    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

impl HostSteps {
    /// Installs the package and records it.
    fn install(
        &self,
        registry: &Registry,
        kind: &ToolchainKind,
        root: &Path,
        size: Option<u64>,
    ) -> Result<()> {
        use install::Steps as _;
        self.step(install::STEP_RESOLVE);
        let resolved = self.resolve()?;
        if let Some(installer) = install::installer(&resolved)? {
            self.run(&installer)?;
            self.step(install::STEP_VERIFY);
            let found = detect_into(&self.host, registry, Some(kind))?;
            // It said it did, but there is nothing new to use.
            return if found.added > 0 {
                Ok(())
            } else {
                Err(Error::new("toolchain.not-found-after")
                    .with("program", installer.program.display().to_string()))
            };
        }
        let toolchain = install::install_resolved(self, resolved, kind, root, size)?;
        registry.add(toolchain).map(drop)
    }

    /// Runs what installs the package, which ends when the user cancels.
    fn run(&self, installer: &install::Installer) -> Result<()> {
        use install::Steps as _;
        self.step(install::STEP_RUN);
        let failed = |reason: String| {
            Error::new("toolchain.run-failed")
                .with("program", installer.program.display().to_string())
                .with("reason", reason)
        };
        let mut command = std::process::Command::new(&installer.program);
        command
            .args(&installer.args)
            .envs(&installer.env)
            .current_dir(std::env::temp_dir());
        let cancelled = Arc::clone(&self.cancelled);
        let ran = self.task.run(&mut command, move |child| {
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    let mut child = child.lock().unwrap_or_else(PoisonError::into_inner);
                    if !matches!(child.try_wait(), Ok(None)) {
                        return;
                    }
                    if cancelled.load(Ordering::SeqCst) {
                        let _ = child.kill();
                        return;
                    }
                }
            });
        });
        let ran = ran.map_err(|error| failed(error.to_string()))?;
        if self.cancelled() {
            return Err(Error::new("task.cancelled"));
        }
        if ran.status.success() {
            Ok(())
        } else {
            Err(failed(ran.status.to_string()))
        }
    }

    fn call(&self, method: &str, args: Value) -> Result<Value> {
        self.host.call_extension(
            PROVIDER_POINT,
            &self.provider.plugin,
            self.provider.id.as_deref(),
            method,
            args,
        )
    }
}

/// Where toolchains of `kind` are installed unless the user says otherwise.
fn default_root(kind: &ToolchainKind) -> Result<PathBuf> {
    let home = std::env::home_dir().ok_or_else(|| Error::new("toolchains.no-home"))?;
    Ok(home
        .join(".devforge")
        .join("toolchains")
        .join(kind.as_str()))
}

#[derive(Debug, Deserialize)]
struct FindParams {
    requirement: ToolchainRequirement,
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T> {
    serde_json::from_value(params)
        .map_err(|error| Error::new("plugin.params.invalid").with("reason", error.to_string()))
}

fn to_value(value: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(value)
        .map_err(|error| Error::new("plugin.result.invalid").with("reason", error.to_string()))
}

impl ToolchainsPlugin {
    /// The plugin keeping its registry in the data folder the IDE names.
    pub fn new() -> Self {
        Self::with_data(std::env::var_os("DEVFORGE_PLUGIN_DATA").map(PathBuf::from))
    }

    /// The plugin keeping its registry in `data`.
    pub fn with_data(data: Option<PathBuf>) -> Self {
        Self {
            data,
            ..Self::default()
        }
    }

    fn registry(&self) -> Result<Arc<Registry>> {
        self.shared_registry()
    }

    fn shared_registry(&self) -> Result<Arc<Registry>> {
        if let Some(registry) = self.registry.read().as_ref() {
            return Ok(Arc::clone(registry));
        }
        let mut registry = self.registry.write();
        // Another call may have opened it meanwhile.
        if let Some(registry) = registry.as_ref() {
            return Ok(Arc::clone(registry));
        }
        let data = self
            .data
            .as_ref()
            .ok_or_else(|| Error::new("toolchains.no-data"))?;
        let opened = Arc::new(Registry::open(&data.join(DATABASE))?);
        *registry = Some(Arc::clone(&opened));
        Ok(opened)
    }

    /// Installs what the notice `id` of `window` offers.
    fn download_offer(&self, host: &Host, window: &str, id: &str) -> Result<Value> {
        let kind = watch::notice_kind(id)?;
        let offer = self
            .watch
            .offer(window, &kind)
            .ok_or_else(|| Error::new("toolchains.offer-gone").with("id", id))?;
        let provider: ProviderRef = parse(offer.provider)?;
        self.start_install(
            host,
            InstallParams {
                kind,
                provider,
                package: offer.package,
                name: Some(offer.name),
                size: offer.size,
                dir: None,
            },
        )
    }

    /// Starts installing a package in the background; answers its task's key.
    fn start_install(&self, host: &Host, params: InstallParams) -> Result<Value> {
        let registry = self.shared_registry()?;
        let root = match params.dir {
            Some(dir) => dir,
            None => default_root(&params.kind)?,
        };
        let number = self.next_install.fetch_add(1, Ordering::SeqCst) + 1;
        let key = format!("install-{number}");
        let name = params.name.unwrap_or_else(|| params.package.clone());
        let task = host.start_task(&key, "task.install", json!({ "name": name }), true)?;
        let cancelled = Arc::new(AtomicBool::new(false));
        self.installs
            .lock()
            .insert(key.clone(), Arc::clone(&cancelled));
        let installs = Arc::clone(&self.installs);
        let steps = HostSteps {
            host: host.clone(),
            provider: params.provider,
            package: params.package,
            task,
            cancelled,
        };
        let kind = params.kind;
        let running = key.clone();
        let watch = self.watch.clone();
        std::thread::Builder::new()
            .name("toolchain-install".into())
            .spawn(move || {
                let outcome = std::fs::create_dir_all(&root)
                    .map_err(|e| devforge_fetched::archive::io_error(&root, &e))
                    .and_then(|()| steps.install(&registry, &kind, &root, params.size));
                installs.lock().remove(&running);
                let HostSteps { host, task, .. } = steps;
                match outcome {
                    Ok(_) => {
                        Self::changed(&host, &kind);
                        let _ = task.succeed();
                        watch.recheck(&host, &registry);
                    }
                    Err(error) => {
                        let _ = task.fail(&error);
                    }
                }
            })
            .map_err(|e| Error::new("process.spawn.failed").with("reason", e.to_string()))?;
        Ok(json!({ "task": key }))
    }

    fn changed(host: &Host, kind: &ToolchainKind) {
        // Only the UI listens; a closed connection is noticed elsewhere.
        let _ = host.emit(None, CHANGED, json!({ "kind": kind }));
    }

    /// Calls `method` of every provider of `kind`: each answer, or the problem it had.
    fn ask_providers(
        host: &Host,
        kind: &ToolchainKind,
        method: &str,
        args: &Value,
    ) -> Result<Asked> {
        let mut answers = Vec::new();
        let mut problems = Vec::new();
        for provider in host
            .extensions(PROVIDER_POINT)?
            .iter()
            .filter(|p| p.callable)
        {
            if provider.data.get("kind").and_then(Value::as_str) != Some(kind.as_str()) {
                continue;
            }
            let who = json!({ "plugin": provider.plugin, "id": provider.id });
            match host.call_extension(
                PROVIDER_POINT,
                &provider.plugin,
                provider.id.as_deref(),
                method,
                args.clone(),
            ) {
                Ok(answer) => answers.push((who, answer)),
                Err(error) => problems.push(json!({
                    "plugin": provider.plugin,
                    "id": provider.id,
                    "error": { "code": error.code(), "params": error.params() },
                })),
            }
        }
        Ok((answers, problems))
    }

    /// What each provider of `kind` offers for download, to choose from.
    fn remote_options(host: &Host, kind: &ToolchainKind) -> Result<Value> {
        let (answers, problems) = Self::ask_providers(host, kind, "remoteOptions", &json!({}))?;
        let providers: Vec<Value> = answers
            .into_iter()
            .map(|(who, options)| {
                json!({ "plugin": who["plugin"], "id": who["id"], "options": options })
            })
            .collect();
        Ok(json!({ "providers": providers, "problems": problems }))
    }

    /// The packages the providers of `kind` offer for `query`, each saying its provider.
    pub(crate) fn list_remote(host: &Host, kind: &ToolchainKind, query: &Value) -> Result<Value> {
        let (answers, mut problems) = Self::ask_providers(host, kind, "listRemote", query)?;
        let mut packages = Vec::new();
        for (who, answer) in answers {
            match answer.get("packages") {
                Some(Value::Array(list)) => {
                    packages.extend(list.iter().cloned().map(|mut package| {
                        if let Value::Object(fields) = &mut package {
                            fields.insert("provider".into(), who.clone());
                        }
                        package
                    }));
                }
                _ => problems.push(json!({
                    "plugin": who["plugin"],
                    "id": who["id"],
                    "error": { "code": "toolchains.provider-invalid", "params": {} },
                })),
            }
        }
        Ok(json!({ "packages": packages, "problems": problems }))
    }

    /// Asks the providers of `kind` (all when `None`) what they find and records it; windows
    /// still missing a toolchain are checked again.
    fn detect(&self, host: &Host, kind: Option<&ToolchainKind>) -> Result<Detection> {
        let registry = self.shared_registry()?;
        let detection = detect_into(host, &registry, kind)?;
        if detection.added > 0 {
            self.watch.recheck(host, &registry);
        } else {
            self.watch.tell(host, &registry);
        }
        Ok(detection)
    }

    /// Records the toolchain of `kind` in `dir`, a folder the user chose.
    fn add_folder(&self, host: &Host, kind: &ToolchainKind, dir: &Path) -> Result<Value> {
        let (answers, problems) =
            Self::ask_providers(host, kind, "verify", &json!({ "dir": dir }))?;
        for problem in &problems {
            eprintln!("toolchains: {} was not taken: {problem}", dir.display());
        }
        let found = answers.into_iter().find_map(|(_, mut answer)| {
            let mut toolchain: Toolchain =
                serde_json::from_value(answer["toolchain"].take()).ok()?;
            toolchain.source = ToolchainSource::Manual;
            (toolchain.kind == *kind).then_some(toolchain)
        });
        let found = found.ok_or_else(|| {
            Error::new("toolchains.not-one").with("path", dir.display().to_string())
        })?;
        let registry = self.shared_registry()?;
        let added = registry.add(found)?;
        Self::changed(host, kind);
        self.watch.recheck(host, &registry);
        to_value(added)
    }

    /// Answers a call of [`REGISTRY_INTERFACE`].
    pub fn serve(&self, call: &ServiceCall) -> Result<Value> {
        if call.implementation != REGISTRY_IMPLEMENTATION {
            return Err(Error::new("plugin.service.unsupported")
                .with("implementation", call.implementation.clone()));
        }
        if matches!(call.method.as_str(), "chosen" | "bound") {
            let BoundParams { project, kind } = parse(call.args.clone())?;
            if call.method == "bound" {
                self.watch.wait_checked(&project, FIRST_CHECK);
            }
            let plugin = &call.caller.plugin;
            self.watch
                .asked(&*self.registry()?, plugin, &project, &kind);
        }
        match call.method.as_str() {
            "list" => {
                let KindParams { kind } = parse(call.args.clone())?;
                to_value(self.registry()?.list(kind.as_ref())?)
            }
            "chosen" => {
                let BoundParams { project, kind } = parse(call.args.clone())?;
                to_value(project::chosen(&*self.registry()?, &project, &kind)?)
            }
            "bound" => {
                let BoundParams { project, kind } = parse(call.args.clone())?;
                to_value(project::bound(&*self.registry()?, &project, &kind)?)
            }
            "default" => {
                let KindParams { kind } = parse(call.args.clone())?;
                let default = match kind {
                    Some(kind) => self.registry()?.default_of(&kind)?,
                    None => None,
                };
                to_value(default)
            }
            other => Err(Error::new("toolchains.service-method").with("method", other)),
        }
    }

    /// Handles one request of the plugin's UI.
    fn handle(&self, host: &Host, method: &str, params: Value) -> Result<Value> {
        match method {
            "toolchains/list" => {
                let KindParams { kind } = parse(params)?;
                to_value(self.registry()?.list(kind.as_ref())?)
            }
            "toolchains/get" => {
                let IdParams { id } = parse(params)?;
                to_value(self.registry()?.get(&ToolchainId::parse(&id)?)?)
            }
            "toolchains/add" => {
                let AddParams { toolchain } = parse(params)?;
                let kind = toolchain.kind.clone();
                let registry = self.shared_registry()?;
                let added = registry.add(toolchain)?;
                Self::changed(host, &kind);
                self.watch.recheck(host, &registry);
                to_value(added)
            }
            "toolchains/addFolder" => {
                let FolderParams { kind, dir } = parse(params)?;
                self.add_folder(host, &kind, &dir)
            }
            "toolchains/remove" => {
                let IdParams { id } = parse(params)?;
                let id = ToolchainId::parse(&id)?;
                let registry = self.registry()?;
                let kind = registry.get(&id)?.map(|toolchain| toolchain.kind);
                registry.remove(&id)?;
                if let Some(kind) = kind {
                    Self::changed(host, &kind);
                }
                self.watch.tell(host, &registry);
                Ok(Value::Null)
            }
            "toolchains/setDefault" => {
                let IdParams { id } = parse(params)?;
                let id = ToolchainId::parse(&id)?;
                let registry = self.registry()?;
                registry.set_default(&id)?;
                if let Some(toolchain) = registry.get(&id)? {
                    Self::changed(host, &toolchain.kind);
                }
                self.watch.tell(host, &registry);
                Ok(Value::Null)
            }
            "toolchains/find" => {
                let FindParams { requirement } = parse(params)?;
                to_value(self.registry()?.find(&requirement, Arch::host())?)
            }
            "toolchains/providers" => {
                let providers: Vec<Value> = host
                    .extensions(PROVIDER_POINT)?
                    .into_iter()
                    .filter(|provider| provider.callable)
                    .filter_map(|provider| {
                        let kind = provider.data.get("kind")?.as_str()?.to_string();
                        let product = provider.data.get("product").cloned();
                        Some(json!({
                            "plugin": provider.plugin, "id": provider.id, "kind": kind,
                            "product": product,
                            "downloads": provider.data.get("downloads") != Some(&Value::Bool(false)),
                        }))
                    })
                    .collect();
                Ok(Value::Array(providers))
            }
            "toolchains/remoteOptions" => {
                let RemoteParams { kind, .. } = parse(params)?;
                Self::remote_options(host, &kind)
            }
            "toolchains/listRemote" => {
                let RemoteParams { kind, query } = parse(params)?;
                Self::list_remote(host, &kind, &query)
            }
            "toolchains/resolve" => {
                let ResolveParams { provider, package } = parse(params)?;
                host.call_extension(
                    PROVIDER_POINT,
                    &provider.plugin,
                    provider.id.as_deref(),
                    "resolve",
                    json!({ "id": package }),
                )
            }
            "toolchains/install" => {
                let params: InstallParams = parse(params)?;
                self.start_install(host, params)
            }
            "toolchains/detect" => {
                let KindParams { kind } = parse(params)?;
                to_value(self.detect(host, kind.as_ref())?)
            }
            _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
        }
    }
}

impl Plugin for ToolchainsPlugin {
    fn event(&self, host: &Cx, topic: &str, event: Value) {
        let text = |name: &str| event.get(name).and_then(Value::as_str).unwrap_or_default();
        match topic {
            PROJECT_OPENED => {
                let registry = self.shared_registry().ok();
                let project = PathBuf::from(text("project"));
                self.watch.opened(host, registry, text("window"), project);
                return;
            }
            WINDOW_CLOSED => {
                self.watch.closed(text("window"));
                return;
            }
            NOTICE_ACTION => {
                if text("action") == "download"
                    && let Err(error) = self.download_offer(host, text("window"), text("id"))
                {
                    eprintln!(
                        "toolchains: the offered download did not start: {}",
                        error.code()
                    );
                }
                return;
            }
            NOTICE_DISMISSED => {
                if let Ok(kind) = watch::notice_kind(text("id")) {
                    self.watch.dismissed(text("window"), kind);
                }
                return;
            }
            TASK_CANCELLED => {}
            _ => return,
        }
        let key = event.get("key").and_then(Value::as_str).unwrap_or_default();
        if let Some(flag) = self.installs.lock().get(key) {
            flag.store(true, Ordering::SeqCst);
        }
    }

    fn call_service(&self, _host: &Cx, call: ServiceCall, reply: Reply) {
        reply.send(self.serve(&call));
    }

    fn deactivate(&self, _host: &Cx) -> Result<()> {
        *self.registry.write() = None;
        Ok(())
    }

    fn ui_request(
        &self,
        host: &Cx,
        caller: &UiCaller,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        if method == "toolchains/choices" {
            let Some(project) = &caller.project else {
                return Ok(json!({ "project": null, "choices": {}, "kinds": [] }));
            };
            let key = project.display().to_string();
            let registry = self.registry()?;
            let mut choices = serde_json::Map::new();
            for entry in registry.list(None)? {
                let kind = entry.toolchain.kind;
                if choices.contains_key(kind.as_str()) {
                    continue;
                }
                let id = |found: Option<Toolchain>| found.map(|toolchain| toolchain.id);
                choices.insert(
                    kind.to_string(),
                    json!({
                        "chosen": id(project::chosen(&registry, &key, &kind)?),
                        "used": id(project::bound(&registry, &key, &kind)?),
                    }),
                );
            }
            let providers = watch::HostProviders {
                host,
                registry: &registry,
            };
            let kinds = project::kinds(&providers, project)?;
            return Ok(json!({ "project": project, "choices": choices, "kinds": kinds }));
        }
        if method == "toolchains/kinds" {
            let Some(project) = &caller.project else {
                return Ok(json!({ "project": null, "kinds": [] }));
            };
            let registry = self.registry()?;
            let providers = watch::HostProviders {
                host,
                registry: &registry,
            };
            let mut kinds = Vec::new();
            for kind in status::kinds(&providers, project)? {
                let mut entry = to_value(&kind)?;
                entry["product"] = json!(providers.product(&kind.kind));
                kinds.push(entry);
            }
            return Ok(json!({ "project": project, "kinds": kinds }));
        }
        if method == "toolchains/status" {
            let project = caller
                .project
                .as_ref()
                .ok_or_else(|| Error::new("toolchains.no-project"))?;
            let StatusParams { kind } = parse(params)?;
            self.watch
                .wait_checked(&project.display().to_string(), FIRST_CHECK);
            let registry = self.registry()?;
            let providers = watch::HostProviders {
                host,
                registry: &registry,
            };
            return to_value(status::status(&registry, &providers, project, &kind)?);
        }
        if method == "toolchains/choose" {
            let project = caller
                .project
                .as_ref()
                .ok_or_else(|| Error::new("toolchains.no-project"))?;
            let ChooseParams { kind, id } = parse(params)?;
            let id = id.as_deref().map(ToolchainId::parse).transpose()?;
            let registry = self.shared_registry()?;
            project::choose(&registry, project, &kind, id.as_ref())?;
            Self::changed(host, &kind);
            // Without a choice it is given one again, for which its providers are asked.
            self.watch
                .checked_again(host, registry, &caller.window, &kind);
            return Ok(Value::Null);
        }
        if method == "toolchains/project" {
            let project = caller
                .project
                .clone()
                .ok_or_else(|| Error::new("toolchains.no-project"))?;
            let registry = self.shared_registry()?;
            let providers = watch::HostProviders {
                host,
                registry: &registry,
            };
            let mut detected = std::collections::BTreeSet::new();
            let outcomes = project::check(&registry, &providers, &project, &mut detected)?;
            return Ok(json!({ "project": project, "toolchains": to_value(outcomes)? }));
        }
        self.handle(host, method, params)
    }
}

/// Asks the providers of `kind` (all when `None`) what they find and records it in `registry`.
fn detect_into(
    host: &Host,
    registry: &Registry,
    kind: Option<&ToolchainKind>,
) -> Result<Detection> {
    let mut detection = Detection::default();
    let mut changed = std::collections::BTreeSet::new();
    let providers = host.extensions(PROVIDER_POINT)?;
    for provider in providers.iter().filter(|p| p.callable) {
        let provides = provider.data.get("kind").and_then(Value::as_str);
        if kind.is_some_and(|kind| provides != Some(kind.as_str())) {
            continue;
        }
        let problem = |error: &Error| {
            json!({
                "plugin": provider.plugin,
                "id": provider.id,
                "error": { "code": error.code(), "params": error.params() },
            })
        };
        let answer = host
            .call_extension(
                PROVIDER_POINT,
                &provider.plugin,
                provider.id.as_deref(),
                "detect",
                json!({}),
            )
            .and_then(parse::<Detected>);
        let found = match answer {
            Ok(found) => found.toolchains,
            Err(error) => {
                detection.problems.push(problem(&error));
                continue;
            }
        };
        for toolchain in found {
            detection.found += 1;
            let added = parse::<Toolchain>(toolchain).and_then(|toolchain| {
                let kind = toolchain.kind.clone();
                registry.add(toolchain).map(|added| (kind, added))
            });
            match added {
                Ok((kind, added)) => {
                    if added.updated {
                        detection.updated += 1;
                    } else {
                        detection.added += 1;
                    }
                    changed.insert(kind);
                }
                Err(error) => detection.problems.push(problem(&error)),
            }
        }
    }
    for kind in &changed {
        ToolchainsPlugin::changed(host, kind);
    }
    Ok(detection)
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
