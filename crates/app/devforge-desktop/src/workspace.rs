//! The project model of each open project (`devforge-workspace`): which modules it has, their
//! source roots, dependencies and settings. The core knows no build tool; plugins import the
//! model from a project's build files by contributing to [`PROJECT_IMPORTER_POINT`] with code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.projectImporter"]]
//! id = "sample"
//! impl = "importer"
//! patterns = ["sample.build"]
//! watch = ["**/sample.build"]
//! ```
//!
//! When a window shows a project, the core takes its last model from the cache, then asks every
//! importer with a file matching one of its `patterns` (globs relative to the project root) to
//! `import` (`{project}`): the answer is `{modules, libraries, sdk?}` in the model's shape,
//! without `source`. The entities of an importer carry its `id` as their source; importing
//! again replaces exactly those, and the entities of importers no longer there are dropped.
//! Saving a file matching an importer's `watch` globs imports the project again.
//!
//! The page reads the model with `workspace/get` and hears `workspace/changed`
//! (`{project, diff}`); plugins read it with `workspace/get` (`{project}`) and get the
//! [`CHANGED_EVENT`] event. An importer that finds out more in the background (a full
//! dependency resolution, say) asks for `workspace/reimport` (`{project}`) and answers the
//! next `import` with what it learned.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use devforge_base::{Error, PluginId, ProjectId, Result};
use devforge_plugin_manager::glob_matches;
use devforge_protocol::{Endpoint, Router};
use devforge_store::Store;
use devforge_vfs::VfsPath;
use devforge_workspace::{
    EntitySource, Library, Module, Project, ProjectBuilder, ProjectDiff, SdkRef, WorkspaceCache,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::projects::Shell;
use crate::sessions::{Listeners, from_value, lock, to_value};
use crate::structure::Caller;

/// The platform's extension point for project importers.
pub const PROJECT_IMPORTER_POINT: &str = "org.devlive.devforge.platform.projectImporter";
/// The method an importer answers.
pub const IMPORT: &str = "import";
/// Sent to every session when a project's model changed.
pub const CHANGED: &str = "workspace/changed";
/// The event running plugins get (`{project, diff}`) when a project's model changed.
pub const CHANGED_EVENT: &str = "platform.workspace.changed";

/// One importer, as its plugin's manifest contributes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImporterDef {
    pub plugin: PluginId,
    /// The source its entities carry, e.g. `maven`.
    pub id: String,
    pub implementation: String,
    /// Globs relative to the project root; a matching file makes the importer take part.
    pub patterns: Vec<String>,
    /// Globs of the files whose saving imports the project again.
    pub watch: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ImporterPayload {
    id: String,
    #[serde(rename = "impl")]
    implementation: String,
    patterns: Vec<String>,
    #[serde(default)]
    watch: Vec<String>,
}

/// A `projectImporter` extension of `plugin`.
pub fn importer_def(plugin: &PluginId, payload: &Value) -> Result<ImporterDef> {
    let parsed: ImporterPayload = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", PROJECT_IMPORTER_POINT)
            .with("reason", e.to_string())
    })?;
    if parsed.id == EntitySource::manual().0 {
        return Err(Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", PROJECT_IMPORTER_POINT)
            .with("reason", "the id `manual` is reserved"));
    }
    Ok(ImporterDef {
        plugin: plugin.clone(),
        id: parsed.id,
        implementation: parsed.implementation,
        patterns: parsed.patterns,
        watch: parsed.watch,
    })
}

/// How one importer's last import went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportStatus {
    pub id: String,
    pub plugin: PluginId,
    /// The error code, if it failed; its entities stay as they were.
    pub error: Option<String>,
    /// How long it took, in milliseconds.
    pub millis: u64,
}

/// What `workspace/get` answers.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceInfo {
    pub project: Arc<Project>,
    pub importers: Vec<ImportStatus>,
    /// Whether an import is running.
    pub importing: bool,
}

/// One importer's answer.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ImportResult {
    modules: Vec<Value>,
    libraries: Vec<Value>,
    sdk: Option<SdkRef>,
}

#[derive(Debug)]
struct State {
    project: Arc<Project>,
    importers: Vec<ImportStatus>,
    importing: bool,
    /// Asked to import again while importing.
    again: bool,
}

#[derive(Debug, Deserialize)]
struct ProjectParams {
    project: PathBuf,
}

type ChangeHook = Box<dyn Fn(&Path, &ProjectDiff) + Send + Sync>;

#[derive(Default)]
pub struct Workspaces {
    importers: RwLock<Vec<ImporterDef>>,
    caller: OnceLock<Box<Caller>>,
    on_changed: OnceLock<ChangeHook>,
    projects: Mutex<HashMap<PathBuf, State>>,
    store: Option<Arc<Store>>,
    listeners: Listeners,
}

impl std::fmt::Debug for Workspaces {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workspaces")
            .field("importers", &self.importers)
            .field("projects", &lock(&self.projects).len())
            .finish_non_exhaustive()
    }
}

/// The JSON of an entity with its source set, ready to read as a model entity.
fn with_source(mut entity: Value, source: &str) -> Value {
    if let Some(object) = entity.as_object_mut() {
        object.insert("source".into(), Value::String(source.to_string()));
    }
    entity
}

fn invalid_answer(importer: &ImporterDef, reason: impl ToString) -> Error {
    Error::new("workspace.import.invalid")
        .with("plugin", importer.plugin.as_str())
        .with("importer", &*importer.id)
        .with("reason", reason.to_string())
}

/// `path` relative to `root` with `/` separators, if it is inside it.
fn relative(root: &Path, path: &Path) -> Option<String> {
    let rest = path.strip_prefix(root).ok()?;
    let parts: Vec<_> = rest
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

impl Workspaces {
    /// Projects' models, cached in `store` across runs when there is one.
    pub fn new(store: Option<Arc<Store>>) -> Result<Self> {
        if let Some(store) = &store {
            WorkspaceCache::new(store)?;
        }
        Ok(Self {
            store,
            ..Self::default()
        })
    }

    /// How importers' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    /// Calls `hook` after a project's model changed; set once.
    pub fn on_changed(&self, hook: impl Fn(&Path, &ProjectDiff) + Send + Sync + 'static) {
        let _ = self.on_changed.set(Box::new(hook));
    }

    pub fn add(&self, def: ImporterDef) {
        self.importers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(def);
    }

    pub fn remove_plugin(&self, plugin: &PluginId) {
        self.importers
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|d| &d.plugin != plugin);
    }

    fn importers(&self) -> Vec<ImporterDef> {
        self.importers
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// The model of the project at `root`, if it is open.
    pub fn get(&self, root: &Path) -> Option<WorkspaceInfo> {
        lock(&self.projects).get(root).map(|state| WorkspaceInfo {
            project: Arc::clone(&state.project),
            importers: state.importers.clone(),
            importing: state.importing,
        })
    }

    /// A window shows the project at `root`: its cached model at once, then a fresh import.
    /// Runs the importers on the calling thread.
    pub fn open(&self, root: &Path) {
        let fresh = {
            let mut projects = lock(&self.projects);
            if projects.contains_key(root) {
                false
            } else {
                let project = self.cached(root).unwrap_or_else(|| empty_project(root));
                projects.insert(
                    root.to_path_buf(),
                    State {
                        project: Arc::new(project),
                        importers: Vec::new(),
                        importing: false,
                        again: false,
                    },
                );
                true
            }
        };
        if fresh {
            self.import(root);
        }
    }

    fn cached(&self, root: &Path) -> Option<Project> {
        let store = self.store.as_ref()?;
        let path = VfsPath::from_local(root).ok()?;
        WorkspaceCache::new(store).ok()?.load(&path).ok()?
    }

    /// Asks every importer taking part in the project at `root` for its entities and replaces
    /// theirs. When an import is already running, it runs once more after it instead.
    pub fn import(&self, root: &Path) {
        {
            let mut projects = lock(&self.projects);
            let Some(state) = projects.get_mut(root) else {
                return;
            };
            if state.importing {
                state.again = true;
                return;
            }
            state.importing = true;
        }
        loop {
            self.import_once(root);
            let mut projects = lock(&self.projects);
            let Some(state) = projects.get_mut(root) else {
                return;
            };
            if state.again {
                state.again = false;
                continue;
            }
            state.importing = false;
            return;
        }
    }

    fn import_once(&self, root: &Path) {
        let importers = self.importers();
        let taking_part: Vec<&ImporterDef> = importers
            .iter()
            .filter(|d| has_match(root, &d.patterns))
            .collect();
        let mut statuses = Vec::new();
        let mut answers = Vec::new();
        for importer in &taking_part {
            let started = std::time::Instant::now();
            let answer = self.call(importer, root);
            let millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            match answer {
                Ok(result) => {
                    statuses.push(ImportStatus {
                        id: importer.id.clone(),
                        plugin: importer.plugin.clone(),
                        error: None,
                        millis,
                    });
                    answers.push((importer.id.clone(), result));
                }
                Err(error) => {
                    tracing::warn!(importer = %importer.id, %error, "a project import failed");
                    statuses.push(ImportStatus {
                        id: importer.id.clone(),
                        plugin: importer.plugin.clone(),
                        error: Some(error.code().to_string()),
                        millis,
                    });
                }
            }
        }
        let failed: BTreeSet<String> = statuses
            .iter()
            .filter(|s| s.error.is_some())
            .map(|s| s.id.clone())
            .collect();
        let Some(base) = lock(&self.projects)
            .get(root)
            .map(|s| Arc::clone(&s.project))
        else {
            return;
        };
        let mut builder = ProjectBuilder::new(&base);
        // Entities of importers that no longer take part go; a failed one keeps its own.
        let gone: BTreeSet<EntitySource> = base
            .modules
            .values()
            .map(|m| m.source.clone())
            .chain(base.libraries.values().map(|l| l.source.clone()))
            .filter(|source| {
                source != &EntitySource::manual() && !taking_part.iter().any(|d| d.id == source.0)
            })
            .collect();
        for source in &gone {
            builder.remove_source(source);
        }
        let mut sdk = base.sdk.clone();
        for (id, result) in answers {
            if failed.contains(&id) {
                continue;
            }
            let source = EntitySource::new(id.clone());
            if let Err(error) = builder.replace_source(&source, result.modules, result.libraries) {
                tracing::warn!(importer = %id, %error, "a project import clashed");
                if let Some(status) = statuses.iter_mut().find(|s| s.id == id) {
                    status.error = Some(error.code().to_string());
                }
                continue;
            }
            if result.sdk.is_some() {
                sdk = result.sdk;
            }
        }
        builder.set_sdk(sdk);
        let (project, diff) = builder.build();
        let project = Arc::new(project);
        if let Some(state) = lock(&self.projects).get_mut(root) {
            state.project = Arc::clone(&project);
            state.importers = statuses;
        }
        if let Some(store) = &self.store
            && let Err(error) = WorkspaceCache::new(store).and_then(|cache| cache.save(&project))
        {
            tracing::warn!(%error, "a project model was not cached");
        }
        let project_text = root.display().to_string();
        self.listeners.notify(
            CHANGED,
            json!({ "project": project_text, "diff": diff, "importing": false }),
        );
        if !diff.is_empty()
            && let Some(hook) = self.on_changed.get()
        {
            hook(root, &diff);
        }
    }

    fn call(&self, importer: &ImporterDef, root: &Path) -> Result<Answer> {
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("workspace.unavailable"))?;
        let answer = caller(
            &importer.plugin,
            &importer.implementation,
            IMPORT,
            &json!({ "project": root.display().to_string() }),
        )?;
        let raw: ImportResult =
            serde_json::from_value(answer).map_err(|e| invalid_answer(importer, e))?;
        let modules = raw
            .modules
            .into_iter()
            .map(|m| serde_json::from_value::<Module>(with_source(m, &importer.id)))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| invalid_answer(importer, e))?;
        let libraries = raw
            .libraries
            .into_iter()
            .map(|l| serde_json::from_value::<Library>(with_source(l, &importer.id)))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| invalid_answer(importer, e))?;
        Ok(Answer {
            modules,
            libraries,
            sdk: raw.sdk,
        })
    }

    /// A file was saved: projects it belongs to whose importers watch it import again.
    /// Returns the roots to import, so the caller picks the thread.
    pub fn affected_by(&self, path: &Path) -> Vec<PathBuf> {
        let importers = self.importers();
        lock(&self.projects)
            .keys()
            .filter(|root| {
                relative(root, path).is_some_and(|rel| {
                    importers
                        .iter()
                        .any(|d| d.watch.iter().any(|glob| glob_matches(glob, &rel)))
                })
            })
            .cloned()
            .collect()
    }

    /// Forgets the project at `root` when no window shows it any longer.
    pub fn close(&self, root: &Path) {
        lock(&self.projects).remove(root);
    }

    pub fn listen(&self, endpoint: Endpoint) {
        self.listeners.listen(endpoint);
    }

    /// Adds the `workspace/*` methods of the session of `window` to `router`.
    pub fn serve(
        self: &Arc<Self>,
        window: &str,
        shell: &Arc<dyn Shell>,
        router: &mut Router,
    ) -> Result<()> {
        let (this, shell_get, label) = (Arc::clone(self), Arc::clone(shell), window.to_string());
        router.request("workspace/get", move |_params, _context| {
            let root = shell_get
                .project_of(&label)
                .ok_or_else(|| Error::new("workspace.no-project"))?;
            to_value(&this.get(&root))
        })?;
        let (this, shell_import, label) = (Arc::clone(self), Arc::clone(shell), window.to_string());
        router.request("workspace/reimport", move |_params, _context| {
            let root = shell_import
                .project_of(&label)
                .ok_or_else(|| Error::new("workspace.no-project"))?;
            this.import(&root);
            to_value(&this.get(&root))
        })?;
        Ok(())
    }

    /// Answers a plugin's own `workspace/*` request: `get` (`{project}`) reads a project's
    /// model; `reimport` (`{project}`), for a plugin with an importer, imports an open
    /// project again in the background, as when one of its watched files is saved. An
    /// importer that learns more later (in the background) uses it to hand over the rest.
    pub fn plugin_request(
        self: &Arc<Self>,
        plugin: &PluginId,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        match method {
            "workspace/get" => {
                let ProjectParams { project } = from_value(params)?;
                to_value(&self.get(&project))
            }
            "workspace/reimport" => {
                let ProjectParams { project } = from_value(params)?;
                if !self.importers().iter().any(|d| &d.plugin == plugin) {
                    return Err(
                        Error::new("workspace.not-importer").with("plugin", plugin.as_str())
                    );
                }
                let this = Arc::clone(self);
                std::thread::Builder::new()
                    .name("workspace-reimport".into())
                    .spawn(move || this.import(&project))
                    .map_err(|e| Error::new("workspace.io").with("reason", e.to_string()))?;
                Ok(Value::Null)
            }
            _ => Err(Error::new("process.rpc.method-not-found").with("method", method)),
        }
    }
}

/// One importer's answer, read as model entities.
#[derive(Debug)]
struct Answer {
    modules: Vec<Module>,
    libraries: Vec<Library>,
    sdk: Option<SdkRef>,
}

/// Whether the project at `root` has a file matching one of `globs`: one naming a file is
/// checked directly, the others by a bounded walk.
pub(crate) fn has_match(root: &Path, globs: &[String]) -> bool {
    let (plain, wild): (Vec<&String>, Vec<&String>) =
        globs.iter().partition(|glob| !glob.contains(['*', '?']));
    if plain.iter().any(|glob| root.join(glob).is_file()) {
        return true;
    }
    !wild.is_empty()
        && !crate::project_scan::matching(
            root,
            &BTreeMap::from([((), wild.into_iter().cloned().collect())]),
        )
        .is_empty()
}

fn empty_project(root: &Path) -> Project {
    let name = root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let path = VfsPath::from_local(root).unwrap_or_else(|_| {
        VfsPath::parse(&format!("file://{}", root.display())).expect("a file path")
    });
    Project::new(ProjectId::new(0), name, path)
}

#[cfg(test)]
#[path = "workspace_test.rs"]
mod tests;
