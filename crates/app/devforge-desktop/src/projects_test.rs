use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use devforge_base::Result;
use devforge_store::Store;

use super::{ProjectInfo, Projects, Shell};
use crate::recent::RecentProjects;

#[derive(Debug, Default)]
struct FakeShell {
    pick: Mutex<Option<PathBuf>>,
    shown: Mutex<Vec<ProjectInfo>>,
}

impl Shell for FakeShell {
    fn pick_folder(&self) -> Option<PathBuf> {
        self.pick.lock().expect("pick").take()
    }

    fn show_project(&self, project: &ProjectInfo) -> Result<()> {
        self.shown.lock().expect("shown").push(project.clone());
        Ok(())
    }
}

fn projects(shell: &Arc<FakeShell>) -> Projects {
    let store = Arc::new(Store::in_memory().expect("store"));
    let recent = RecentProjects::new(store, None).expect("recent");
    Projects::new(recent, Arc::clone(shell) as Arc<dyn Shell>)
}

#[test]
fn opening_a_directory_shows_it_and_records_it() {
    let temp = tempfile::tempdir().expect("temp");
    let dir = temp.path().join("demo");
    std::fs::create_dir(&dir).expect("dir");
    let shell = Arc::new(FakeShell::default());
    let projects = projects(&shell);

    let opened = projects.open(&dir).expect("open");
    assert_eq!(opened.name, "demo");
    let canonical = dir.canonicalize().expect("canonical").display().to_string();
    assert_eq!(opened.path, canonical);
    assert_eq!(*shell.shown.lock().expect("shown"), vec![opened]);
    let recent = projects.recent().list().expect("list");
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].path, canonical);
}

#[test]
fn refuses_missing_paths_and_files() {
    let temp = tempfile::tempdir().expect("temp");
    let file = temp.path().join("file.txt");
    std::fs::write(&file, "x").expect("file");
    let shell = Arc::new(FakeShell::default());
    let projects = projects(&shell);

    let missing = projects
        .open(&temp.path().join("gone"))
        .expect_err("missing");
    assert_eq!(missing.code(), "project.not-found");
    let not_dir = projects.open(&file).expect_err("file");
    assert_eq!(not_dir.code(), "project.not-a-directory");
    assert!(shell.shown.lock().expect("shown").is_empty());
    assert!(projects.recent().list().expect("list").is_empty());
}

#[test]
fn picking_opens_the_chosen_directory_or_nothing() {
    let temp = tempfile::tempdir().expect("temp");
    let shell = Arc::new(FakeShell::default());
    let projects = projects(&shell);
    assert_eq!(projects.pick_and_open().expect("cancelled"), None);

    *shell.pick.lock().expect("pick") = Some(temp.path().to_path_buf());
    let opened = projects.pick_and_open().expect("picked");
    assert!(opened.is_some());
    assert_eq!(shell.shown.lock().expect("shown").len(), 1);
}
