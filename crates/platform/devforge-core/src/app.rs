//! Application and project lifecycle.
//!
//! [`Application`] wires the platform services together and owns the root scope; disposing it
//! tears everything down in reverse order. Each open project gets a child scope, a child message
//! bus (application events reach it, project events stay inside) and a child service container
//! (project services override application ones). A project starts from its cached model and is
//! refreshed by importers through [`ProjectHandle::update_model`].

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use devforge_base::{Error, PluginId, ProjectId, Result};
use devforge_ext::{DisposeReport, ExtensionRegistry, MessageBus, Scope, ServiceContainer, Topic};
use devforge_settings::Settings;
use devforge_store::Store;
use devforge_tasks::{TaskHistory, TaskManager};
use devforge_vfs::{FileKind, Vfs, VfsPath};
use devforge_workspace::{Project, ProjectBuilder, ProjectDiff, WorkspaceCache};
use serde::{Deserialize, Serialize};

use crate::commands::CommandRegistry;
use crate::documents::DocumentManager;
use crate::trust::{TrustState, TrustStore};

#[derive(Debug, Clone)]
pub struct AppConfig {
    /// Directory for the application database and other state.
    pub data_dir: PathBuf,
    pub version: String,
    pub max_parallel_tasks: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum LifecycleEvent {
    Started { version: String },
    ProjectOpened { id: ProjectId, root: VfsPath },
    ProjectClosing { id: ProjectId },
    ProjectClosed { id: ProjectId },
    ShuttingDown,
}

pub const LIFECYCLE: Topic<LifecycleEvent> = Topic::new("platform.lifecycle");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectModelChanged {
    pub id: ProjectId,
    pub diff: ProjectDiff,
}

/// Published on the project's bus.
pub const PROJECT_MODEL_CHANGED: Topic<ProjectModelChanged> =
    Topic::new("platform.projectModelChanged");

/// An open project.
pub struct ProjectHandle {
    pub id: ProjectId,
    pub root: VfsPath,
    pub scope: Arc<Scope>,
    pub bus: Arc<MessageBus>,
    pub services: Arc<ServiceContainer>,
    model: RwLock<Arc<Project>>,
    trust: RwLock<TrustState>,
}

impl fmt::Debug for ProjectHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProjectHandle")
            .field("id", &self.id)
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl ProjectHandle {
    pub fn trust(&self) -> TrustState {
        self.trust.read().unwrap_or_else(|p| p.into_inner()).clone()
    }

    pub fn is_trusted(&self) -> bool {
        self.trust().is_trusted()
    }

    /// Fails with `trust.required` in restricted mode; call before running project code.
    pub fn require_trust(&self, feature: &str) -> Result<()> {
        if self.is_trusted() {
            Ok(())
        } else {
            Err(Error::new("trust.required")
                .with("feature", feature)
                .with("project", self.root.to_string()))
        }
    }

    /// The current model snapshot.
    pub fn model(&self) -> Arc<Project> {
        Arc::clone(&self.model.read().unwrap_or_else(|p| p.into_inner()))
    }

    /// Builds the next model; when anything changed it is published on the project bus.
    pub fn update_model(
        &self,
        change: impl FnOnce(&mut ProjectBuilder) -> Result<()>,
    ) -> Result<ProjectDiff> {
        let diff = {
            let mut model = self.model.write().unwrap_or_else(|p| p.into_inner());
            let mut builder = ProjectBuilder::new(&model);
            change(&mut builder)?;
            let (next, diff) = builder.build();
            *model = Arc::new(next);
            diff
        };
        if !diff.is_empty() {
            let _ = self.bus.publish(
                &PROJECT_MODEL_CHANGED,
                &ProjectModelChanged {
                    id: self.id,
                    diff: diff.clone(),
                },
            );
        }
        Ok(diff)
    }
}

pub struct Application {
    pub version: String,
    pub scope: Arc<Scope>,
    pub bus: Arc<MessageBus>,
    pub extensions: Arc<ExtensionRegistry>,
    pub services: Arc<ServiceContainer>,
    pub commands: Arc<CommandRegistry>,
    pub settings: Arc<Settings>,
    pub tasks: TaskManager,
    pub vfs: Arc<Vfs>,
    pub store: Arc<Store>,
    pub documents: Arc<DocumentManager>,
    pub trust: Arc<TrustStore>,
    projects: Mutex<BTreeMap<ProjectId, Arc<ProjectHandle>>>,
    next_project: Mutex<u32>,
}

impl fmt::Debug for Application {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Application")
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl Application {
    /// Opens the application database and starts the platform services.
    pub fn start(config: AppConfig) -> Result<Arc<Self>> {
        let store = Arc::new(Store::open(&config.data_dir.join("devforge.db"))?);
        WorkspaceCache::new(&store)?;
        TaskHistory::new(&store)?;
        let scope = Scope::root("app");
        let bus = MessageBus::new("app");
        let vfs = Arc::new(Vfs::new());
        let trust = Arc::new(TrustStore::new(Arc::clone(&store), Arc::clone(&bus))?);
        let app = Arc::new(Self {
            trust,
            version: config.version.clone(),
            services: ServiceContainer::new("app", Arc::clone(&scope), None),
            extensions: Arc::new(ExtensionRegistry::new()),
            commands: CommandRegistry::new(),
            settings: Settings::new(Arc::clone(&bus)),
            tasks: TaskManager::new(Arc::clone(&bus), config.max_parallel_tasks),
            documents: DocumentManager::new(Arc::clone(&vfs), Arc::clone(&bus)),
            vfs,
            store,
            scope,
            bus,
            projects: Mutex::new(BTreeMap::new()),
            next_project: Mutex::new(0),
        });
        app.register_platform_services()?;
        let _ = app.bus.publish(
            &LIFECYCLE,
            &LifecycleEvent::Started {
                version: config.version,
            },
        );
        Ok(app)
    }

    /// Makes the platform services reachable through the service container.
    fn register_platform_services(&self) -> Result<()> {
        let platform = PluginId::platform();
        let owner = self.scope.child(PluginId::PLATFORM);
        macro_rules! expose {
            ($ty:ty, $value:expr) => {{
                let value: $ty = $value;
                self.services
                    .register::<$ty, _>(&platform, &owner, move |_| Ok(value.clone()))?;
            }};
        }
        expose!(Arc<ExtensionRegistry>, Arc::clone(&self.extensions));
        expose!(Arc<CommandRegistry>, Arc::clone(&self.commands));
        expose!(Arc<Settings>, Arc::clone(&self.settings));
        expose!(TaskManager, self.tasks.clone());
        expose!(Arc<Vfs>, Arc::clone(&self.vfs));
        expose!(Arc<DocumentManager>, Arc::clone(&self.documents));
        expose!(Arc<TrustStore>, Arc::clone(&self.trust));
        Ok(())
    }

    fn projects(&self) -> MutexGuard<'_, BTreeMap<ProjectId, Arc<ProjectHandle>>> {
        self.projects.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn open_projects(&self) -> Vec<Arc<ProjectHandle>> {
        self.projects().values().cloned().collect()
    }

    pub fn project(&self, id: ProjectId) -> Option<Arc<ProjectHandle>> {
        self.projects().get(&id).cloned()
    }

    /// Opens the project rooted at `root`, or returns it when it is already open.
    pub fn open_project(&self, root: &VfsPath) -> Result<Arc<ProjectHandle>> {
        if self.scope.is_disposed() {
            return Err(Error::new("app.shut-down"));
        }
        if let Some(existing) = self.projects().values().find(|p| &p.root == root) {
            return Ok(Arc::clone(existing));
        }
        if self.vfs.metadata(root)?.kind != FileKind::Directory {
            return Err(Error::new("project.root.not-a-directory").with("path", root.to_string()));
        }
        let id = {
            let mut next = self.next_project.lock().unwrap_or_else(|p| p.into_inner());
            *next += 1;
            ProjectId::new(*next)
        };
        let name = root.file_name().unwrap_or("project").to_string();
        let cached = WorkspaceCache::new(&self.store)?.load(root)?;
        let model = match cached {
            Some(mut project) => {
                project.id = id;
                project
            }
            None => Project::new(id, name, root.clone()),
        };
        let scope = self.scope.child(&format!("project-{}", id.raw()));
        let handle = Arc::new(ProjectHandle {
            id,
            root: root.clone(),
            services: ServiceContainer::new(
                &format!("project-{}", id.raw()),
                Arc::clone(&scope),
                Some(Arc::clone(&self.services)),
            ),
            bus: self.bus.child(&format!("project-{}", id.raw())),
            scope,
            model: RwLock::new(Arc::new(model)),
            trust: RwLock::new(self.trust.state_of(root)?),
        });
        self.projects().insert(id, Arc::clone(&handle));
        let _ = self.bus.publish(
            &LIFECYCLE,
            &LifecycleEvent::ProjectOpened {
                id,
                root: root.clone(),
            },
        );
        Ok(handle)
    }

    /// Re-evaluates the trust of every open project (after a decision changed) and returns the
    /// projects whose state changed.
    pub fn refresh_trust(&self) -> Result<Vec<ProjectId>> {
        let mut changed = Vec::new();
        for project in self.open_projects() {
            let state = self.trust.state_of(&project.root)?;
            let mut current = project.trust.write().unwrap_or_else(|p| p.into_inner());
            if *current != state {
                *current = state;
                changed.push(project.id);
            }
        }
        Ok(changed)
    }

    /// Saves the project model to the cache and disposes everything the project owns.
    pub fn close_project(&self, id: ProjectId) -> Result<DisposeReport> {
        let handle = self
            .project(id)
            .ok_or_else(|| Error::new("project.not-open").with("project", id.raw()))?;
        let _ = self
            .bus
            .publish(&LIFECYCLE, &LifecycleEvent::ProjectClosing { id });
        let saved = WorkspaceCache::new(&self.store).and_then(|cache| cache.save(&handle.model()));
        if let Err(error) = &saved {
            tracing::warn!(code = error.code(), "failed to cache the project model");
        }
        let report = handle.scope.dispose();
        self.projects().remove(&id);
        let _ = self
            .bus
            .publish(&LIFECYCLE, &LifecycleEvent::ProjectClosed { id });
        Ok(report)
    }

    /// Closes every project, archives finished tasks and disposes the application.
    pub fn shutdown(&self) -> DisposeReport {
        let _ = self.bus.publish(&LIFECYCLE, &LifecycleEvent::ShuttingDown);
        let mut report = DisposeReport::default();
        let ids: Vec<ProjectId> = self.projects().keys().copied().collect();
        for id in ids {
            if let Ok(project_report) = self.close_project(id) {
                report.failures.extend(project_report.failures);
                report.leaks.extend(project_report.leaks);
            }
        }
        if let Ok(history) = TaskHistory::new(&self.store)
            && let Err(error) = history.archive_finished(&self.tasks)
        {
            tracing::warn!(code = error.code(), "failed to archive task history");
        }
        let app_report = self.scope.dispose();
        report.failures.extend(app_report.failures);
        report.leaks.extend(app_report.leaks);
        report
    }
}

#[cfg(test)]
#[path = "app_test.rs"]
mod tests;
