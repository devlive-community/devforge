//! Coverage: which lines of a project's code a run went through.
//!
//! A plugin measures the runs of configuration types by contributing to [`COVERAGE_POINT`]:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.coverage"]]
//! id = "sample"
//! impl = "sample"
//! types = ["com.example.sample/app"]   # run configuration types, as `<plugin>/<id>`
//! ```
//!
//! To run with coverage its code is asked [`ATTACH`] with `{project, configuration, launch}`,
//! `launch` being `{command, args, env, cwd}` as the type's code answered it, and answers
//! `{launch, data}`: the command to run instead, and whatever it needs to find what that
//! recorded. When the program has ended it is asked [`REPORT`] with `{project, configuration,
//! data}` and answers `{files: [{path, covered, partly, missed}]}`: the lines of each source
//! file, counted from 1, that ran, ran in part and did not run. Other lines hold no code.
//!
//! A window keeps the report of its latest such run. `coverage/changed` (`{execution, error}`)
//! tells its page of a new one, or of why there is none. `coverage/get` answers `null` or
//! `{execution, name, files: [{path, covered, partly, missed}]}` with the counts of lines,
//! `coverage/lines` (`{path}`) the lines of one file, or `null` when the report does not have it
//! or the file changed since the run, and `coverage/clear` forgets the report. The project's
//! latest report is there again the next time it is opened, its `execution` then `null`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use devforge_base::{Error, PluginId, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::projects::Shell;
use crate::run_history::{PastCoverage, RunHistory};
use crate::sessions::{Windows, from_value, lock, to_value};

/// The platform's extension point for what measures coverage.
pub const COVERAGE_POINT: &str = "org.devlive.devforge.platform.coverage";
/// The method asked for the command that measures itself.
pub const ATTACH: &str = "attach";
/// The method asked for what a run went through.
pub const REPORT: &str = "report";
/// Sent to a window's page when its report changed.
pub const CHANGED: &str = "coverage/changed";

/// What measures the coverage of some run configuration types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measurer {
    pub plugin: PluginId,
    pub implementation: String,
    pub types: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MeasurerPayload {
    #[serde(rename = "id")]
    _id: String,
    #[serde(rename = "impl")]
    implementation: String,
    types: Vec<String>,
}

/// A plugin's contribution `payload` to [`COVERAGE_POINT`].
pub fn measurer(plugin: &PluginId, payload: &Value) -> Result<Measurer> {
    let parsed: MeasurerPayload = serde_json::from_value(payload.clone()).map_err(|e| {
        Error::new("plugin.contribution.invalid")
            .with("plugin", plugin.as_str())
            .with("contribution", COVERAGE_POINT)
            .with("reason", e.to_string())
    })?;
    Ok(Measurer {
        plugin: plugin.clone(),
        implementation: parsed.implementation,
        types: parsed.types,
    })
}

/// The lines of a source file that hold code, counted from 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileLines {
    pub path: PathBuf,
    #[serde(default)]
    pub covered: Vec<u32>,
    /// Those of which only a part ran, such as one branch.
    #[serde(default)]
    pub partly: Vec<u32>,
    #[serde(default)]
    pub missed: Vec<u32>,
}

/// What [`REPORT`] answers.
#[derive(Debug, Deserialize)]
pub struct ReportAnswer {
    pub files: Vec<FileLines>,
}

#[derive(Debug)]
struct Report {
    /// None for a run of an earlier session.
    execution: Option<u64>,
    name: String,
    /// When the program started: a file written later is not the one that ran.
    started: SystemTime,
    files: BTreeMap<PathBuf, FileLines>,
}

#[derive(Debug, Deserialize)]
struct PathParams {
    path: PathBuf,
}

impl Report {
    fn new(execution: Option<u64>, past: PastCoverage) -> Self {
        Self {
            execution,
            name: past.name,
            started: past.started,
            files: past
                .files
                .into_iter()
                .map(|f| (f.path.clone(), f))
                .collect(),
        }
    }
}

/// The latest report of each window.
pub struct Coverage {
    windows: Arc<Windows>,
    shell: Arc<dyn Shell>,
    history: OnceLock<Arc<RunHistory>>,
    reports: Mutex<BTreeMap<String, Report>>,
}

impl Coverage {
    pub fn new(windows: Arc<Windows>, shell: Arc<dyn Shell>) -> Self {
        Self {
            windows,
            shell,
            history: OnceLock::new(),
            reports: Mutex::default(),
        }
    }

    /// Where reports are kept for the next time a project is opened; set once.
    pub fn set_history(&self, history: Arc<RunHistory>) {
        let _ = self.history.set(history);
    }

    /// Does `work` with what is kept of the project of `window`.
    fn past<T>(
        &self,
        window: &str,
        work: impl FnOnce(&RunHistory, &Path) -> Result<T>,
    ) -> Option<T> {
        let (history, root) = (self.history.get()?, self.shell.project_of(window)?);
        work(history, &root)
            .inspect_err(|error| tracing::warn!(%error, "the kept coverage is out of reach"))
            .ok()
    }

    /// Takes up the report an earlier session left when `window` has none.
    fn restore(&self, window: &str) {
        if lock(&self.reports).contains_key(window) {
            return;
        }
        if let Some(Some(past)) = self.past(window, RunHistory::coverage) {
            lock(&self.reports)
                .entry(window.to_string())
                .or_insert_with(|| Report::new(None, past));
        }
    }

    /// Takes what `execution` of `window`, a run of the configuration `name` started at
    /// `started`, went through, or why that is not known; the report before it stays then.
    pub fn take(
        &self,
        window: &str,
        execution: u64,
        name: &str,
        started: SystemTime,
        files: Result<Vec<FileLines>>,
    ) {
        let error = match files {
            Ok(files) => {
                let past = PastCoverage {
                    name: name.to_string(),
                    started,
                    files,
                };
                self.past(window, |history, root| history.keep_coverage(root, &past));
                let report = Report::new(Some(execution), past);
                lock(&self.reports).insert(window.to_string(), report);
                None
            }
            Err(error) => Some(error),
        };
        self.windows.notify(
            window,
            CHANGED,
            json!({ "execution": execution, "error": error }),
        );
    }

    /// What `coverage/get` answers.
    pub fn summary(&self, window: &str) -> Value {
        self.restore(window);
        let reports = lock(&self.reports);
        let Some(report) = reports.get(window) else {
            return Value::Null;
        };
        let files: Vec<Value> = report
            .files
            .values()
            .map(|file| {
                json!({
                    "path": file.path,
                    "covered": file.covered.len(),
                    "partly": file.partly.len(),
                    "missed": file.missed.len(),
                })
            })
            .collect();
        json!({ "execution": report.execution, "name": report.name, "files": files })
    }

    /// The lines of the file at `path`, unless it changed since it ran.
    pub fn lines(&self, window: &str, path: &PathBuf) -> Option<FileLines> {
        let reports = lock(&self.reports);
        let report = reports.get(window)?;
        let file = report.files.get(path)?;
        let written = path.metadata().and_then(|m| m.modified()).ok()?;
        (written <= report.started).then(|| file.clone())
    }

    /// Forgets the report of `window` for good.
    pub fn clear(&self, window: &str) -> bool {
        self.past(window, RunHistory::forget_coverage);
        self.window_closed(window)
    }

    /// Lets go of the report of `window`; it is there again when its project is.
    pub fn window_closed(&self, window: &str) -> bool {
        lock(&self.reports).remove(window).is_some()
    }

    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("coverage/get", move |_params, _context| {
            Ok(this.summary(&label))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("coverage/lines", move |params, _context| {
            let params: PathParams = from_value(params)?;
            to_value(&this.lines(&label, &params.path))
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("coverage/clear", move |_params, _context| {
            if this.clear(&label) {
                let nothing = json!({ "execution": null, "error": null });
                this.windows.notify(&label, CHANGED, nothing);
            }
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

impl std::fmt::Debug for Coverage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Coverage").finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "coverage_test.rs"]
mod tests;
