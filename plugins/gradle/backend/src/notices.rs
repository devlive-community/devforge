//! What a window showing a project is told when one of its Gradle builds cannot be imported
//! with what this machine has ([`Problem`]): "Gradle 8.7 of `app` runs on JDK 8 to 21, and
//! none is on this machine. [Choose a JDK…] [Import Again]".
//!
//! The project keeps the model it had (or one module) meanwhile. **Choose…** opens the
//! toolchains plugin's settings page, where one can be downloaded; **Import Again** imports the
//! project again, which takes the notice away once the build can be imported.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::jdk::Problem;

/// The toolchains plugin's settings page.
pub const TOOLCHAINS_PAGE: &str = "toolchains";
/// The button that imports the project again.
pub const RETRY: &str = "retry";

/// The notice id for the build at `build`.
pub fn notice_id(build: &Path) -> String {
    format!("jvm:{}", build.display())
}

/// The notice for `problem` of the build at `build`.
pub fn notice(build: &Path, problem: &Problem) -> Value {
    let name = build.file_name().map_or_else(
        || build.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let choose =
        |label: &str| json!({ "id": "choose", "label": label, "settings": TOOLCHAINS_PAGE });
    let retry = json!({ "id": RETRY, "label": "notice.retry" });
    let (message, params, actions) = match problem {
        Problem::NoGradle => (
            "notice.no-gradle",
            json!({ "build": name }),
            vec![choose("notice.choose-gradle"), retry],
        ),
        Problem::NoJdk { gradle, min, max } => (
            "notice.no-jdk",
            json!({ "build": name, "gradle": gradle, "min": min, "max": max }),
            vec![choose("notice.choose-jdk"), retry],
        ),
        Problem::NamedMissing { path } => (
            "notice.named-missing",
            json!({ "build": name, "path": path }),
            vec![retry],
        ),
        Problem::NamedIncompatible {
            path,
            java,
            gradle,
            min,
            max,
        } => (
            "notice.named-incompatible",
            json!({
                "build": name,
                "path": path,
                "java": java,
                "gradle": gradle,
                "min": min,
                "max": max,
            }),
            vec![retry],
        ),
    };
    json!({
        "id": notice_id(build),
        "tone": "warning",
        "message": message,
        "params": params,
        "actions": actions,
    })
}

/// A notice to show or take away in a window.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Show { window: String, notice: Value },
    Clear { window: String, id: String },
}

/// The windows and the projects they show, and the builds' problems.
#[derive(Debug, Default)]
pub struct Notices {
    windows: BTreeMap<String, PathBuf>,
    /// By build: its project and its notice.
    problems: BTreeMap<PathBuf, (PathBuf, Value)>,
    /// Notices closed in a window, until its project opens again.
    dismissed: BTreeSet<(String, String)>,
}

impl Notices {
    /// `window` shows `project`: its builds' notices.
    pub fn opened(&mut self, window: &str, project: &Path) -> Vec<Change> {
        self.windows
            .insert(window.to_string(), project.to_path_buf());
        self.dismissed.retain(|(w, _)| w != window);
        self.problems
            .values()
            .filter(|(owner, _)| owner == project)
            .map(|(_, notice)| Change::Show {
                window: window.to_string(),
                notice: notice.clone(),
            })
            .collect()
    }

    /// The build at `build` of `project` has `problem`, or none.
    pub fn report(
        &mut self,
        project: &Path,
        build: &Path,
        problem: Option<&Problem>,
    ) -> Vec<Change> {
        let id = notice_id(build);
        let windows: Vec<String> = self
            .windows
            .iter()
            .filter(|(_, shown)| shown.as_path() == project)
            .map(|(window, _)| window.clone())
            .collect();
        match problem {
            Some(problem) => {
                let notice = notice(build, problem);
                let same = self
                    .problems
                    .get(build)
                    .is_some_and(|(_, known)| *known == notice);
                self.problems
                    .insert(build.to_path_buf(), (project.to_path_buf(), notice.clone()));
                if same {
                    return Vec::new();
                }
                windows
                    .into_iter()
                    .filter(|window| !self.dismissed.contains(&(window.clone(), id.clone())))
                    .map(|window| Change::Show {
                        window,
                        notice: notice.clone(),
                    })
                    .collect()
            }
            None => {
                if self.problems.remove(build).is_none() {
                    return Vec::new();
                }
                windows
                    .into_iter()
                    .map(|window| Change::Clear {
                        window,
                        id: id.clone(),
                    })
                    .collect()
            }
        }
    }

    /// The user closed notice `id` in `window`.
    pub fn dismissed(&mut self, window: &str, id: &str) {
        self.dismissed.insert((window.to_string(), id.to_string()));
    }

    /// The user pressed a button of notice `id`, which took it away: the project of its build,
    /// whose next import shows it again if the problem stays.
    pub fn acted(&mut self, id: &str) -> Option<PathBuf> {
        let build = self
            .problems
            .keys()
            .find(|build| notice_id(build) == id)?
            .clone();
        self.problems.remove(&build).map(|(project, _)| project)
    }
}

#[cfg(test)]
#[path = "notices_test.rs"]
mod tests;
