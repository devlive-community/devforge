//! `devforge-cli open-project`: starts the core headless, opens a project, reports what it
//! knows about it and shuts down. Used as an end-to-end smoke test of the platform lifecycle.

use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_core::{AppConfig, Application};
use devforge_vfs::VfsPath;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub name: String,
    pub root: String,
    pub modules: Vec<String>,
    pub libraries: usize,
    pub sdk: Option<String>,
    /// Problems found by validating the model, as error codes.
    pub problems: Vec<String>,
    /// Whether the shutdown released everything cleanly.
    pub clean_shutdown: bool,
}

impl ProjectSummary {
    pub fn render_text(&self) -> String {
        let mut out = format!("{} ({})\n", self.name, self.root);
        out.push_str(&format!("  modules:   {}\n", self.modules.len()));
        for module in &self.modules {
            out.push_str(&format!("    - {module}\n"));
        }
        out.push_str(&format!("  libraries: {}\n", self.libraries));
        out.push_str(&format!(
            "  sdk:       {}\n",
            self.sdk.as_deref().unwrap_or("(none)")
        ));
        for problem in &self.problems {
            out.push_str(&format!("  problem:   {problem}\n"));
        }
        if !self.clean_shutdown {
            out.push_str("  warning:   shutdown reported leaks or failed cleanups\n");
        }
        out
    }
}

/// The per-user data directory of the application.
pub fn default_data_dir() -> Result<PathBuf> {
    const APP: &str = "org.devlive.devforge";
    let env = |key: &str| {
        std::env::var_os(key)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = env("DEVFORGE_DATA_DIR") {
        return Ok(dir);
    }
    let base = if cfg!(target_os = "windows") {
        env("APPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        env("XDG_DATA_HOME").or_else(|| env("HOME").map(|home| home.join(".local/share")))
    };
    base.map(|dir| dir.join(APP))
        .ok_or_else(|| Error::new("cli.data-dir.unknown"))
}

pub fn open(path: &Path, data_dir: &Path) -> Result<ProjectSummary> {
    let absolute = devforge_base::path::canonical(path).map_err(|err| {
        Error::new("cli.path.invalid")
            .with("path", path.display().to_string())
            .with("reason", err.to_string())
    })?;
    let root = VfsPath::from_local(&absolute)?;
    let app = Application::start(AppConfig {
        data_dir: data_dir.to_path_buf(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        max_parallel_tasks: std::thread::available_parallelism().map_or(2, usize::from),
    })?;
    let summary = app.open_project(&root).map(|project| {
        let model = project.model();
        ProjectSummary {
            name: model.name.clone(),
            root: root.to_string(),
            modules: model.modules.keys().cloned().collect(),
            libraries: model.libraries.len(),
            sdk: model
                .sdk
                .as_ref()
                .map(|sdk| format!("{}:{}", sdk.kind, sdk.name)),
            problems: model
                .validate()
                .iter()
                .map(|error| error.code().to_string())
                .collect(),
            clean_shutdown: false,
        }
    });
    let report = app.shutdown();
    let mut summary = summary?;
    summary.clean_shutdown = report.is_clean();
    Ok(summary)
}

pub fn run(path: &Path, data_dir: Option<&Path>, json: bool) -> Result<()> {
    let data_dir = match data_dir {
        Some(dir) => dir.to_path_buf(),
        None => default_data_dir()?,
    };
    let summary = open(path, &data_dir)?;
    if json {
        let text = serde_json::to_string_pretty(&summary)
            .map_err(|err| Error::new("cli.output.failed").with("reason", err.to_string()))?;
        println!("{text}");
    } else {
        print!("{}", summary.render_text());
    }
    Ok(())
}

#[cfg(test)]
#[path = "open_project_test.rs"]
mod tests;
