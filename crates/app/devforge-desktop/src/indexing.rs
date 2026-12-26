//! Keeping the indexes of the projects windows show up to date. A project's indexes start with
//! its first window that asks `index/status`; its files are compared with what was indexed,
//! and what changed is indexed as a task of the platform's, files open in an editor first.
//! The project is watched meanwhile, and indexed again where it changes.
//!
//! While files wait the indexes are incomplete ("dumb mode"): [`Indexing::is_dumb`] tells
//! what depends on them, and the pages hear [`CHANGED`] (`{root, state, done, total}`, `state`
//! one of `indexing`, `ready`, `paused`). Cancelling the task pauses the indexing until
//! `index/resume`; a change to the project does not start it again meanwhile.
//!
//! Each project keeps its indexes in a folder of its own under the index root, named by the
//! hash of its path.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use devforge_base::{Error, PluginId, Result};
use devforge_index::{FileIndexer, Options, Priority, ProjectIndex, Stamp};
use devforge_protocol::Router;
use devforge_tasks::{TaskId, TaskSpec};
use serde::Serialize;
use serde_json::{Value, json};

use crate::documents::Documents;
use crate::i18n::PLATFORM;
use crate::project_watch::{HIDDEN, ProjectWatch};
use crate::projects::Shell;
use crate::sessions::{Windows, lock, to_value};
use crate::tasks::Tasks;

/// What the pages hear when the indexing of a project moves on.
pub const CHANGED: &str = "index/changed";
/// Files indexed between two looks at cancellation and progress. The index stays locked
/// meanwhile (some 30 ms on a laptop); a smaller batch leaves the indexing threads idle more.
const BATCH: usize = 128;
/// Files of a project indexed at most.
const MAX_FILES: usize = 500_000;
/// The least time between two progress notices.
const NOTICE_EVERY: Duration = Duration::from_millis(250);

/// How the indexing of a project stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Indexing,
    Ready,
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub root: String,
    pub state: State,
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Default)]
struct Run {
    task: Option<TaskId>,
    /// The last task, kept in the list of tasks until the next one starts.
    last: Option<TaskId>,
    /// The project changed since it was last compared.
    rescan: bool,
    paused: bool,
}

struct Project {
    root: PathBuf,
    index: Mutex<ProjectIndex>,
    run: Mutex<Run>,
}

impl Project {
    fn status(&self) -> Status {
        let (dumb, progress) = {
            let index = lock(&self.index);
            (index.is_dumb(), index.progress())
        };
        let paused = lock(&self.run).paused;
        Status {
            root: self.root.display().to_string(),
            state: match (paused, dumb) {
                (true, true) => State::Paused,
                (false, true) => State::Indexing,
                _ => State::Ready,
            },
            done: progress.done,
            total: progress.total,
        }
    }
}

type Projects = Arc<Mutex<HashMap<PathBuf, Arc<Project>>>>;

pub struct Indexing {
    root: OnceLock<PathBuf>,
    shell: Arc<dyn Shell>,
    tasks: Arc<Tasks>,
    windows: Arc<Windows>,
    documents: Arc<Documents>,
    indexers: Mutex<Vec<Arc<dyn FileIndexer>>>,
    /// The ids of the indexes plugins declared, among `indexers`.
    declared: Mutex<Vec<String>>,
    projects: Projects,
    watch: OnceLock<ProjectWatch>,
}

impl std::fmt::Debug for Indexing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Indexing")
            .field("root", &self.root.get())
            .field("projects", &lock(&self.projects).len())
            .finish_non_exhaustive()
    }
}

impl Indexing {
    pub fn new(
        shell: Arc<dyn Shell>,
        tasks: Arc<Tasks>,
        windows: Arc<Windows>,
        documents: Arc<Documents>,
    ) -> Arc<Self> {
        let this = Arc::new(Self {
            root: OnceLock::new(),
            shell,
            tasks,
            windows,
            documents,
            indexers: Mutex::default(),
            declared: Mutex::default(),
            projects: Arc::default(),
            watch: OnceLock::new(),
        });
        let weak = Arc::downgrade(&this);
        let _ = this.watch.set(ProjectWatch::new(move |root, changes| {
            if let Some(this) = weak.upgrade() {
                this.changed(root);
                // Open files changed on disk (a checkout, a restore, another program) show
                // what is there now, unless they have unsaved changes.
                this.documents.files_changed(changes);
            }
        }));
        this
    }

    /// Where projects keep their indexes; set once, before any project is indexed.
    pub fn set_root(&self, root: PathBuf) {
        let _ = self.root.set(root);
    }

    /// Adds an index of the platform's, for the projects opened from now on.
    pub fn add_indexer(&self, indexer: Arc<dyn FileIndexer>) {
        lock(&self.indexers).push(indexer);
    }

    /// Puts `indexer` in place of the index of the same id, in the projects opened from now on
    /// and in those open: one of another version starts over in each.
    pub fn replace_indexer(self: &Arc<Self>, indexer: Arc<dyn FileIndexer>) {
        {
            let mut indexers = lock(&self.indexers);
            match indexers.iter_mut().find(|i| i.id() == indexer.id()) {
                Some(found) if found.version() == indexer.version() => return,
                Some(found) => *found = Arc::clone(&indexer),
                None => indexers.push(Arc::clone(&indexer)),
            }
        }
        let projects: Vec<Arc<Project>> = lock(&self.projects).values().cloned().collect();
        for project in projects {
            if let Err(error) = lock(&project.index).replace(Arc::clone(&indexer)) {
                tracing::warn!(code = error.code(), %error, "index not replaced");
                continue;
            }
            lock(&project.run).rescan = true;
            if let Err(error) = self.start(&project) {
                tracing::warn!(code = error.code(), %error, "indexing did not start");
            }
        }
    }

    /// Takes the index `id` away, from the projects opened from now on and from those open,
    /// with what they stored of it.
    pub fn remove_indexer(&self, id: &str) {
        lock(&self.indexers).retain(|indexer| indexer.id() != id);
        let projects: Vec<Arc<Project>> = lock(&self.projects).values().cloned().collect();
        for project in projects {
            if let Err(error) = lock(&project.index).remove(id) {
                tracing::warn!(code = error.code(), %error, "index not removed");
            }
        }
    }

    /// Makes `indexers` the indexes plugins declare: those no longer among them go away, new
    /// ones and changed ones are built.
    pub fn set_declared(self: &Arc<Self>, indexers: &[Arc<dyn FileIndexer>]) {
        let gone: Vec<String> = {
            let mut declared = lock(&self.declared);
            let gone = declared
                .iter()
                .filter(|id| !indexers.iter().any(|i| i.id() == id.as_str()))
                .cloned()
                .collect();
            *declared = indexers.iter().map(|i| i.id().to_string()).collect();
            gone
        };
        for id in gone {
            self.remove_indexer(&id);
        }
        for indexer in indexers {
            self.replace_indexer(Arc::clone(indexer));
        }
    }

    /// What `read` makes of the indexes of the project at `root`; none when no window showed
    /// it yet.
    pub fn read<T>(&self, root: &Path, read: impl FnOnce(&ProjectIndex) -> T) -> Option<T> {
        let project = lock(&self.projects).get(root).cloned()?;
        let index = lock(&project.index);
        Some(read(&index))
    }

    /// Whether a task indexes a project now.
    #[cfg(test)]
    pub fn is_busy(&self) -> bool {
        lock(&self.projects)
            .values()
            .any(|p| lock(&p.run).task.is_some())
    }

    /// Whether the indexes of the project at `root` are incomplete (or not started).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_dumb(&self, root: &Path) -> bool {
        lock(&self.projects)
            .get(root)
            .is_none_or(|p| lock(&p.index).is_dumb())
    }

    /// Stops watching the project of a window that closed.
    pub fn window_closed(&self, window: &str) {
        if let Some(watch) = self.watch.get() {
            watch.window_closed(window);
        }
    }

    /// The status of the project of `window`, its indexing started if it was not.
    pub fn status(self: &Arc<Self>, window: &str) -> Result<Option<Status>> {
        let Some(root) = self.shell.project_of(window) else {
            return Ok(None);
        };
        let project = self.project(&root)?;
        if let Some(watch) = self.watch.get() {
            watch.watch(window, &root);
        }
        Ok(Some(project.status()))
    }

    /// Pauses the indexing of the project of `window`.
    pub fn pause(&self, window: &str) -> Result<()> {
        let Some(project) = self.known(window) else {
            return Ok(());
        };
        let task = {
            let mut run = lock(&project.run);
            run.paused = true;
            run.task
        };
        if let Some(task) = task {
            // Already finished: nothing to stop.
            let _ = self.tasks.cancel(task);
        }
        self.notify(&project);
        Ok(())
    }

    /// Takes up the indexing of the project of `window` again.
    pub fn resume(self: &Arc<Self>, window: &str) -> Result<()> {
        let Some(project) = self.known(window) else {
            return Ok(());
        };
        {
            let mut run = lock(&project.run);
            run.paused = false;
            run.rescan = true;
        }
        self.start(&project)
    }

    fn known(&self, window: &str) -> Option<Arc<Project>> {
        let root = self.shell.project_of(window)?;
        lock(&self.projects).get(&root).cloned()
    }

    /// The project at `root`, opened and started on first use.
    fn project(self: &Arc<Self>, root: &Path) -> Result<Arc<Project>> {
        if let Some(found) = lock(&self.projects).get(root) {
            return Ok(Arc::clone(found));
        }
        let base = self
            .root
            .get()
            .ok_or_else(|| Error::new("index.unavailable"))?;
        let index = ProjectIndex::open(
            &base.join(folder_name(root)),
            env!("CARGO_PKG_VERSION"),
            Options::default(),
            lock(&self.indexers).clone(),
        )?;
        let project = Arc::new(Project {
            root: root.to_path_buf(),
            index: Mutex::new(index),
            run: Mutex::new(Run {
                rescan: true,
                ..Run::default()
            }),
        });
        let project = Arc::clone(
            lock(&self.projects)
                .entry(root.to_path_buf())
                .or_insert(project),
        );
        self.start(&project)?;
        Ok(project)
    }

    /// Files of the watched project at `root` changed.
    fn changed(self: &Arc<Self>, root: &Path) {
        let project = lock(&self.projects).get(root).cloned();
        if let Some(project) = project {
            lock(&project.run).rescan = true;
            if let Err(error) = self.start(&project) {
                tracing::warn!(code = error.code(), %error, "indexing did not start");
            }
        }
    }

    /// Starts the task indexing `project`, unless it is paused or runs already.
    fn start(self: &Arc<Self>, project: &Arc<Project>) -> Result<()> {
        let mut run = lock(&project.run);
        if run.paused || run.task.is_some() {
            return Ok(());
        }
        let name = project.root.file_name().map_or_else(
            || project.root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let spec = TaskSpec::new("index.task", PluginId::parse(PLATFORM)?)
            .param("project", name)
            .of(&project.root);
        let (this, target) = (Arc::downgrade(self), Arc::clone(project));
        let task = self
            .tasks
            .spawn(spec, move |context| work(&this, &target, context))?;
        run.task = Some(task);
        // One indexing task in the list of tasks at a time, not one per change.
        if let Some(last) = run.last.replace(task) {
            self.tasks.forget(last);
        }
        drop(run);
        self.notify(project);
        Ok(())
    }

    fn notify(&self, project: &Project) {
        let status = project.status();
        self.windows
            .notify_all(CHANGED, serde_json::to_value(status).unwrap_or(Value::Null));
    }

    /// Paths of the open documents, which are indexed first.
    fn open_paths(&self) -> Vec<PathBuf> {
        self.documents
            .open_documents()
            .into_iter()
            .map(|document| PathBuf::from(document.path))
            .collect()
    }

    /// Adds the `index/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("index/status", move |_params, _context| {
            to_value(&this.status(&label)?)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("index/pause", move |_params, _context| {
            this.pause(&label)?;
            Ok(json!({}))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("index/resume", move |_params, _context| {
            this.resume(&label)?;
            Ok(json!({}))
        })?;
        Ok(())
    }
}

/// The task's work: compare the files when the project changed, index what waits, until
/// nothing does; a cancelled task pauses the project.
fn work(
    indexing: &Weak<Indexing>,
    project: &Arc<Project>,
    context: &devforge_tasks::TaskContext,
) -> Result<Value> {
    let mut noticed = Instant::now();
    let outcome = loop {
        let Some(this) = indexing.upgrade() else {
            break Ok(());
        };
        if context.check_cancelled().is_err() {
            lock(&project.run).paused = true;
            break Err(Error::cancelled());
        }
        let rescan = std::mem::take(&mut lock(&project.run).rescan);
        if rescan {
            let open = this.open_paths();
            let files = scan(&project.root, &open);
            if let Err(error) = lock(&project.index).sync(files) {
                break Err(error);
            }
        }
        let (done, progress) = {
            let mut index = lock(&project.index);
            match index.run(BATCH) {
                Ok(done) => (done, index.progress()),
                Err(error) => break Err(error),
            }
        };
        if progress.total > 0 {
            #[allow(clippy::cast_precision_loss)]
            context.progress(Some(progress.done as f32 / progress.total as f32), None);
        }
        if noticed.elapsed() >= NOTICE_EVERY {
            this.notify(project);
            noticed = Instant::now();
        }
        if done == 0 {
            // Done unless the project changed meanwhile; decided while no change can slip in.
            let mut run = lock(&project.run);
            if !run.rescan {
                run.task = None;
                break Ok(());
            }
        }
    };
    let flushed = lock(&project.index).flush();
    if outcome.is_err() {
        lock(&project.run).task = None;
    }
    if let Some(this) = indexing.upgrade() {
        this.notify(project);
    }
    outcome.and(flushed).map(|()| json!({}))
}

/// The files of the project at `root` (hidden folders of version control left out), with
/// their stamps; those of `open` first.
fn scan(root: &Path, open: &[PathBuf]) -> Vec<(PathBuf, Stamp, Priority)> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(listing) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in listing.flatten() {
            let name = entry.file_name();
            if HIDDEN.iter().any(|hidden| name == *hidden) {
                continue;
            }
            // Links are not followed, so a link to a parent never loops.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                // Hidden folders hold tools' copies and caches (`.claude/worktrees`, `.idea`),
                // which the project model and the language servers leave out too: indexed, their
                // copies of the project's classes would answer beside the real ones.
                if name.to_string_lossy().starts_with('.') {
                    continue;
                }
                pending.push(path);
            } else if kind.is_file()
                && let Ok(metadata) = entry.metadata()
            {
                let priority = if open.contains(&path) {
                    Priority::Open
                } else {
                    Priority::Project
                };
                found.push((path, Stamp::of(&metadata), priority));
                if found.len() >= MAX_FILES {
                    return found;
                }
            }
        }
    }
    found
}

/// The folder of the project at `root` under the index root.
fn folder_name(root: &Path) -> String {
    devforge_index::hash(root.to_string_lossy().as_bytes())[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
#[path = "indexing_test.rs"]
mod tests;
