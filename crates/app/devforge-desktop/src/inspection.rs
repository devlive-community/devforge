//! Inspecting the code of a whole project: the problems an editor would show in each of its
//! files, listed together. Those come from the providers of structure ([`crate::structure`])
//! and the file checkers ([`crate::file_checkers`]) of the plugins, asked file by file; what
//! language servers find is not part of it, as they only look at open files.
//!
//! `inspection/run` streams `{done, total, files: [{path, relative, problems}]}` and answers
//! the [`Summary`]; cancelling the request stops it. A problem is `{line, from, to, severity}`
//! (UTF-16, on its first line) with `message`, or with `plugin`, `key` and `params` naming a
//! message of that plugin. Hidden folders and those of dependencies and build output are left
//! out. A plugin that keeps failing is not asked again; the summary names it.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_protocol::Router;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::decorations::Severity;
use crate::documents::Documents;
use crate::file_checkers::FileCheckers;
use crate::find_in_files::read_text;
use crate::project_scan::is_own;
use crate::search::Search;
use crate::sessions::{lock, to_value};
use crate::structure::{Call, Caller, Structures};

/// Tells a page to show its problems and inspect the project.
pub const OPEN: &str = "inspection/open";
/// An inspection stops after this many problems.
pub const MAX_PROBLEMS: usize = 5_000;
/// How long a plugin may take for one file: the first one may wait for the project's model.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// A plugin that failed this often is not asked again.
const MAX_FAILURES: usize = 5;
/// The longest wait before what was found is sent.
const BATCH_WAIT: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// Zero-based.
    pub line: usize,
    pub from: usize,
    pub to: usize,
    pub severity: Severity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<PluginId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub params: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileProblems {
    pub path: String,
    pub relative: String,
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// Files looked at.
    pub files: usize,
    pub problems: usize,
    /// It stopped at [`MAX_PROBLEMS`].
    pub limited: bool,
    /// The plugins that could not look at some file.
    pub failed: Vec<PluginId>,
}

pub struct Inspection {
    search: Arc<Search>,
    documents: Arc<Documents>,
    structures: Arc<Structures>,
    checkers: Arc<FileCheckers>,
    caller: OnceLock<Box<Caller>>,
}

impl std::fmt::Debug for Inspection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inspection").finish_non_exhaustive()
    }
}

/// Where lines start in a text, to place byte offsets.
struct Lines<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        let starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        Self { text, starts }
    }

    /// The line of `start..end` and the part of it on that line, in UTF-16 units.
    fn place(&self, start: usize, end: usize) -> (usize, usize, usize) {
        let start = self.text.floor_char_boundary(start);
        let line = self.starts.partition_point(|at| *at <= start) - 1;
        let begin = self.starts[line];
        let rest = &self.text[begin..];
        let shown = rest.split('\n').next().unwrap_or_default();
        let line_end = begin + shown.trim_end_matches('\r').len();
        let end = self.text.floor_char_boundary(end).min(line_end).max(start);
        let units = |to: usize| self.text[begin..to].encode_utf16().count();
        (line, units(start), units(end))
    }
}

impl Inspection {
    pub fn new(
        search: Arc<Search>,
        documents: Arc<Documents>,
        structures: Arc<Structures>,
        checkers: Arc<FileCheckers>,
    ) -> Self {
        Self {
            search,
            documents,
            structures,
            checkers,
            caller: OnceLock::new(),
        }
    }

    /// How plugins' code is reached, for up to [`CALL_TIMEOUT`]; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    /// The problems of the file at `path` as it is in its editor, else on disk.
    fn of_file(&self, project: &Path, path: &Path, call: &Call<'_>) -> Vec<Problem> {
        let saved = read_text(path);
        let Some(text) = self.documents.text_of(path).or_else(|| saved.clone()) else {
            return Vec::new();
        };
        let lines = Lines::new(&text);
        let mut found: Vec<Problem> = Vec::new();
        // A failure is counted by `call`.
        for problem in self
            .structures
            .problems(path, &text, call)
            .unwrap_or_default()
        {
            let (line, from, to) = lines.place(problem.start as usize, problem.end as usize);
            found.push(Problem {
                line,
                from,
                to,
                severity: problem.severity,
                message: None,
                plugin: problem.plugin,
                key: Some(problem.key),
                params: problem.params,
            });
        }
        // Checkers read the file on disk: their places are off while it has unsaved changes.
        if saved.as_deref() == Some(&*text) {
            for problem in self.checkers.problems(project, path, &text, call) {
                let (start, end) = (problem.range.start(), problem.range.end());
                let (line, from, to) = lines.place(start.to_usize(), end.to_usize());
                found.push(Problem {
                    line,
                    from,
                    to,
                    severity: problem.severity,
                    message: Some(problem.message),
                    plugin: None,
                    key: None,
                    params: Map::new(),
                });
            }
        }
        found.sort_by_key(|p| (p.line, p.from));
        found.dedup();
        found
    }

    /// Inspects the project of `window`, handing `(done, total, files)` to `emit` as it goes.
    pub fn run(
        &self,
        window: &str,
        token: &CancellationToken,
        emit: &mut dyn FnMut(usize, usize, Vec<FileProblems>),
    ) -> Result<Summary> {
        let (root, files) = self
            .search
            .project_files(window)
            .ok_or_else(|| Error::new("search.project.none"))?;
        let caller = self
            .caller
            .get()
            .ok_or_else(|| Error::new("plugin.not-running"))?;
        let failures: Mutex<BTreeMap<PluginId, usize>> = Mutex::default();
        let call = |plugin: &PluginId, implementation: &str, method: &str, args: &Value| {
            if lock(&failures)
                .get(plugin)
                .is_some_and(|n| *n >= MAX_FAILURES)
            {
                return Err(Error::new("plugin.not-running"));
            }
            caller(plugin, implementation, method, args).inspect_err(|error| {
                tracing::warn!(%plugin, code = error.code(), %error, "a file was not inspected");
                *lock(&failures).entry(plugin.clone()).or_default() += 1;
            })
        };
        let wanted: Vec<_> = files
            .iter()
            .filter(|(relative, _)| is_own(relative))
            .map(|(relative, _)| (relative, root.join(relative)))
            .filter(|(_, path)| {
                self.structures.provider_for(path).is_some() || self.checkers.takes(path)
            })
            .collect();
        let mut summary = Summary::default();
        let mut batch = Vec::new();
        emit(0, wanted.len(), Vec::new());
        let mut sent = Instant::now();
        for (relative, path) in &wanted {
            if token.is_cancelled() {
                break;
            }
            let mut problems = self.of_file(&root, path, &call);
            summary.files += 1;
            problems.truncate(MAX_PROBLEMS - summary.problems);
            summary.problems += problems.len();
            if !problems.is_empty() {
                batch.push(FileProblems {
                    path: path.display().to_string(),
                    relative: (*relative).clone(),
                    problems,
                });
            }
            summary.limited = summary.problems >= MAX_PROBLEMS;
            if summary.limited || sent.elapsed() >= BATCH_WAIT {
                emit(summary.files, wanted.len(), std::mem::take(&mut batch));
                sent = Instant::now();
            }
            if summary.limited {
                break;
            }
        }
        emit(summary.files, wanted.len(), batch);
        summary.failed = lock(&failures).keys().cloned().collect();
        Ok(summary)
    }

    /// Adds `inspection/run` for `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("inspection/run", move |_, context| {
            let mut seq = 0;
            let summary = this.run(&label, &context.token, &mut |done, total, files| {
                // A chunk that cannot be sent means the page went away; the token stops us.
                let chunk = json!({ "done": done, "total": total, "files": files });
                let _ = context.stream(seq, chunk, false);
                seq += 1;
            })?;
            to_value(&summary)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "inspection_test.rs"]
mod tests;
