//! The projects whose own tools may run (ESLint, Prettier, and Vue's), which the user is asked
//! once for each: they run code that came with the project. The answers are kept in the plugin's
//! data folder, where no project can write its own.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The notice's id and its buttons.
pub const NOTICE: &str = "project-tools";
pub const ALLOW: &str = "allow";
pub const NEVER: &str = "never";
/// The notice that tells why ESLint does not work.
pub const FAILED: &str = "eslint-failed";

/// The notice that tells what Vue components need.
pub const WITHOUT_VUE: &str = "vue-missing";

const FILE: &str = "allowed-projects.json";

/// A notice for a window.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Show(String, Value),
    Clear(String, &'static str),
}

#[derive(Debug, Default)]
pub struct Consent {
    file: Option<PathBuf>,
    allowed: BTreeSet<PathBuf>,
    /// The project each window shows.
    windows: BTreeMap<String, PathBuf>,
    /// The projects with a file for one of its tools, not answered yet.
    asking: BTreeSet<PathBuf>,
    /// The projects the notice was closed for: asked again when the IDE starts next.
    closed: BTreeSet<PathBuf>,
    /// Why ESLint failed last in a project, to tell it once.
    failed: BTreeMap<PathBuf, String>,
}

fn question(project: &Path) -> Value {
    let name = project.file_name().map_or_else(
        || project.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    json!({
        "id": NOTICE,
        "tone": "info",
        "message": "tools.ask",
        "params": { "project": name },
        "actions": [
            { "id": ALLOW, "label": "tools.allow", "primary": true },
            { "id": NEVER, "label": "tools.never" },
        ],
    })
}

impl Consent {
    /// The answers kept in `data`.
    pub fn load(data: Option<&Path>) -> Self {
        let file = data.map(|data| data.join(FILE));
        let allowed = file
            .as_ref()
            .and_then(|file| std::fs::read_to_string(file).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            file,
            allowed,
            ..Self::default()
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let written = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, json!(self.allowed).to_string()));
        if let Err(error) = written {
            eprintln!("devforge-javascript: the allowed projects were not kept: {error}");
        }
    }

    fn showing(&self, project: &Path) -> Vec<String> {
        self.windows
            .iter()
            .filter(|(_, shown)| shown.as_path() == project)
            .map(|(window, _)| window.clone())
            .collect()
    }

    /// Whether the tools of `project` may run; if that is not known, what asks for it.
    pub fn ask(&mut self, project: &Path) -> (bool, Vec<Change>) {
        if self.allowed.contains(project) {
            return (true, Vec::new());
        }
        if self.closed.contains(project) || !self.asking.insert(project.to_path_buf()) {
            return (false, Vec::new());
        }
        let ask = |window| Change::Show(window, question(project));
        (false, self.showing(project).into_iter().map(ask).collect())
    }

    /// Whether the user has yet to answer for `project`.
    pub fn asking(&self, project: &Path) -> bool {
        self.asking.contains(project)
    }

    /// The project shown in a window that `file` is in.
    pub fn project_of(&self, file: &Path) -> Option<PathBuf> {
        let around = self.windows.values().filter(|p| file.starts_with(p));
        around.max_by_key(|p| p.as_os_str().len()).cloned()
    }

    /// Tells the windows of `project` what is missing for its Vue components.
    pub fn without_vue(&self, project: &Path) -> Vec<Change> {
        let notice = json!({ "id": WITHOUT_VUE, "tone": "info", "message": "vue.missing" });
        let tell = |window| Change::Show(window, notice.clone());
        self.showing(project).into_iter().map(tell).collect()
    }

    /// `window` shows `project` now, or shows it anew.
    pub fn opened(&mut self, window: &str, project: &Path) -> Vec<Change> {
        let before = self.windows.insert(window.into(), project.to_path_buf());
        if self.asking.contains(project) {
            return vec![Change::Show(window.into(), question(project))];
        }
        if before.is_some_and(|before| before != project) {
            return vec![
                Change::Clear(window.into(), NOTICE),
                Change::Clear(window.into(), FAILED),
                Change::Clear(window.into(), WITHOUT_VUE),
            ];
        }
        Vec::new()
    }

    /// The user allowed the project of `window`.
    pub fn allow(&mut self, window: &str) -> Vec<Change> {
        let Some(project) = self.windows.get(window).cloned() else {
            return Vec::new();
        };
        self.asking.remove(&project);
        let shown = self.showing(&project);
        self.allowed.insert(project);
        self.save();
        let clear = |window| Change::Clear(window, NOTICE);
        shown.into_iter().map(clear).collect()
    }

    /// The user closed the question in `window`.
    pub fn close(&mut self, window: &str) -> Vec<Change> {
        let Some(project) = self.windows.get(window).cloned() else {
            return Vec::new();
        };
        self.asking.remove(&project);
        let shown = self.showing(&project);
        self.closed.insert(project);
        let clear = |window| Change::Clear(window, NOTICE);
        shown.into_iter().map(clear).collect()
    }

    /// Forgets every answer, as no project's tools are used any more.
    pub fn forget(&mut self) -> Vec<Change> {
        let kept = !self.allowed.is_empty();
        self.allowed.clear();
        self.asking.clear();
        self.closed.clear();
        self.failed.clear();
        if kept {
            self.save();
        }
        self.windows
            .keys()
            .flat_map(|window| [NOTICE, FAILED].map(|notice| Change::Clear(window.clone(), notice)))
            .collect()
    }

    /// ESLint checked a file of `project`, or failed for `reason`, which is told once.
    pub fn outcome(&mut self, project: &Path, reason: Option<&str>) -> Vec<Change> {
        let before = match reason {
            Some(reason) => self.failed.insert(project.into(), reason.into()),
            None => self.failed.remove(project),
        };
        if before.as_deref() == reason {
            return Vec::new();
        }
        let tell = |window| match reason {
            Some(reason) => Change::Show(
                window,
                json!({
                    "id": FAILED,
                    "tone": "warning",
                    "message": "eslint.failed",
                    "params": { "reason": reason },
                }),
            ),
            None => Change::Clear(window, FAILED),
        };
        self.showing(project).into_iter().map(tell).collect()
    }
}

#[cfg(test)]
#[path = "consent_test.rs"]
mod tests;
