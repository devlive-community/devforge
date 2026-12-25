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
    /// The addresses opened in the browser.
    pub opened: Mutex<Vec<String>>,
    /// The paths shown in the file manager.
    pub revealed: Mutex<Vec<PathBuf>>,
    /// The paths moved to the trash.
    pub trashed: Mutex<Vec<PathBuf>>,
    /// The projects of other computers shown: how they are reached, and their paths.
    pub remote: Mutex<Vec<(crate::remote::Reach, String)>>,
}

impl Shell for FakeShell {
    fn pick_folder(&self) -> Option<PathBuf> {
        self.pick.lock().expect("pick").take()
    }

    fn save_file(&self, _name: &str) -> Option<PathBuf> {
        self.pick.lock().expect("pick").take()
    }

    fn pick_file(&self, _directory: Option<&std::path::Path>) -> Option<PathBuf> {
        self.pick.lock().expect("pick").take()
    }

    fn show_project(&self, project: &ProjectInfo) -> Result<()> {
        self.shown.lock().expect("shown").push(project.clone());
        Ok(())
    }

    fn show_remote(&self, reach: &crate::remote::Reach, path: &str) -> Result<()> {
        let shown = (reach.clone(), path.to_string());
        self.remote.lock().expect("remote").push(shown);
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

    fn open_url(&self, url: &str) -> Result<()> {
        self.opened.lock().expect("opened").push(url.to_string());
        Ok(())
    }

    fn reveal(&self, path: &std::path::Path) -> Result<()> {
        self.revealed
            .lock()
            .expect("revealed")
            .push(path.to_path_buf());
        Ok(())
    }

    fn trash(&self, paths: &[std::path::PathBuf]) -> Result<()> {
        // Gone from where it was, as the system's trash would take it.
        for path in paths {
            if path.is_dir() {
                std::fs::remove_dir_all(path)
            } else {
                std::fs::remove_file(path)
            }
            .map_err(|e| {
                devforge_base::Error::new("file.trash-failed").with("reason", e.to_string())
            })?;
            self.trashed.lock().expect("trashed").push(path.clone());
        }
        Ok(())
    }
}

/// Projects over an in-memory database and `shell`.
pub fn projects(shell: &Arc<FakeShell>) -> Projects {
    let store = Arc::new(Store::in_memory().expect("store"));
    let recent = RecentProjects::new(store, None).expect("recent");
    Projects::new(recent, Arc::clone(shell) as Arc<dyn Shell>)
}

/// The process host's test plugin (`fixtures/echo-plugin`), built once per test run.
pub fn echo_plugin() -> &'static std::path::Path {
    static PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let target_dir = root.join("target/process-fixtures");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let status =
            std::process::Command::new(cargo)
                .args(["build", "--quiet", "--manifest-path"])
                .arg(root.join(
                    "crates/plugin-host/devforge-process-host/fixtures/echo-plugin/Cargo.toml",
                ))
                .arg("--target-dir")
                .arg(&target_dir)
                .env_remove("RUSTFLAGS")
                .env_remove("CARGO_ENCODED_RUSTFLAGS")
                .status()
                .expect("run cargo to build the test plugin");
        assert!(status.success(), "building the test plugin failed");
        let name = format!("echo-plugin{}", std::env::consts::EXE_SUFFIX);
        target_dir.join("debug").join(name)
    })
}

/// The language bridge's test server (`fixtures/fake-server`), built once per test run.
pub fn fake_language_server() -> &'static std::path::Path {
    static PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let target_dir = root.join("target/process-fixtures");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let status = std::process::Command::new(cargo)
            .args(["build", "--quiet", "--manifest-path"])
            .arg(root.join("crates/lang/devforge-lsp-bridge/fixtures/fake-server/Cargo.toml"))
            .arg("--target-dir")
            .arg(&target_dir)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .status()
            .expect("run cargo to build the test server");
        assert!(status.success(), "building the test server failed");
        let name = format!("fake-server{}", std::env::consts::EXE_SUFFIX);
        target_dir.join("debug").join(name)
    })
}

/// The debug bridge's test adapter (`fixtures/fake-adapter`), built once per test run.
pub fn fake_debug_adapter() -> &'static std::path::Path {
    static PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let target_dir = root.join("target/process-fixtures");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let status = std::process::Command::new(cargo)
            .args(["build", "--quiet", "--manifest-path"])
            .arg(root.join("crates/lang/devforge-dap-bridge/fixtures/fake-adapter/Cargo.toml"))
            .arg("--target-dir")
            .arg(&target_dir)
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .status()
            .expect("run cargo to build the test adapter");
        assert!(status.success(), "building the test adapter failed");
        let name = format!("fake-adapter{}", std::env::consts::EXE_SUFFIX);
        target_dir.join("debug").join(name)
    })
}

/// File checkers of no documents.
pub fn file_checkers() -> Arc<crate::file_checkers::FileCheckers> {
    let documents = crate::documents::Documents::new().expect("documents");
    let translations = crate::i18n::Translations::new(Vec::new()).expect("translations");
    crate::file_checkers::FileCheckers::new(
        Arc::new(documents),
        Arc::default(),
        Arc::new(translations),
    )
}

/// New projects over a shell that picks nothing.
pub fn new_projects() -> Arc<crate::new_projects::NewProjects> {
    Arc::new(crate::new_projects::NewProjects::new(
        Arc::new(FakeShell::default()),
        None,
    ))
}

/// AI providers reached through plugins that are not there.
pub fn ai() -> Arc<devforge_ai::Ai> {
    Arc::new(devforge_ai::Ai::new(Arc::new(
        crate::ai_providers::PluginBackend::default(),
    )))
}
