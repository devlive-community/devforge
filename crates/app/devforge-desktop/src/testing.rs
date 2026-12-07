//! Test doubles shared by the crate's tests.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use devforge_base::Result;
use devforge_store::Store;

use crate::projects::{ProjectInfo, Projects, Shell};
use crate::recent::RecentProjects;

/// A shell that records what it was asked to do.
#[derive(Debug, Default)]
pub struct FakeShell {
    /// What the next folder picker returns.
    pub pick: Mutex<Option<PathBuf>>,
    pub shown: Mutex<Vec<ProjectInfo>>,
    pub closed: Mutex<Vec<String>>,
    pub quit: std::sync::atomic::AtomicBool,
    /// The project each window shows.
    pub projects: Mutex<std::collections::HashMap<String, PathBuf>>,
}

impl Shell for FakeShell {
    fn pick_folder(&self) -> Option<PathBuf> {
        self.pick.lock().expect("pick").take()
    }

    fn pick_file(&self, _directory: Option<&std::path::Path>) -> Option<PathBuf> {
        self.pick.lock().expect("pick").take()
    }

    fn show_project(&self, project: &ProjectInfo) -> Result<()> {
        self.shown.lock().expect("shown").push(project.clone());
        Ok(())
    }

    fn close_window(&self, window: &str) -> Result<()> {
        self.closed.lock().expect("closed").push(window.to_string());
        Ok(())
    }

    fn project_of(&self, window: &str) -> Option<PathBuf> {
        self.projects.lock().expect("projects").get(window).cloned()
    }

    fn quit(&self) {
        self.quit.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Projects over an in-memory database and `shell`.
pub fn projects(shell: &Arc<FakeShell>) -> Projects {
    let store = Arc::new(Store::in_memory().expect("store"));
    let recent = RecentProjects::new(store, None).expect("recent");
    Projects::new(recent, Arc::clone(shell) as Arc<dyn Shell>)
}
