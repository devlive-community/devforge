//! File checkers: tools that look for problems in a file as it is on disk, such as a code style
//! checker, whose findings are shown in the editor beside the language's own problems.
//!
//! A plugin checks files by contributing to [`FILE_CHECKER_POINT`] with code:
//!
//! ```toml
//! [[extensions."org.devlive.devforge.platform.fileChecker"]]
//! id = "sample"
//! extensions = [".sample"]
//! impl = "checker"
//! ```
//!
//! When a file is opened in a project's window, and each time it is saved, the core calls the
//! checker's `check` method with `{project, path}`, off the thread that opened it. It answers
//! `{findings: [{line, column?, length?, severity?, message, source?, code?}]}` (`line` and `column`
//! from 1, `severity` `error`, `warning`, the default, or `info`, `message` as shown, or
//! instead `key`, a message of the plugin, and its `params`), or `null` when it does not check
//! the file. A finding marks `length` characters
//! from its column, by default the word there, or without a column its line.
//! Findings for a text edited since are not shown: saving it checks it again. A plugin whose
//! findings depend on more than the file, such as the project's classes, sends [`RECHECK`] when
//! that changed: the open files it checks are checked again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use devforge_base::{PluginId, Result};
use devforge_core::{DocumentId, DocumentSnapshot};
use devforge_text::{TextRange, TextSize};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::decorations::{ByteDiagnostic, Decorations, Severity};
use crate::documents::Documents;
use crate::i18n::Translations;
use crate::sessions::lock;
use crate::structure::{Call, Caller, ProviderDef, file_provider};

/// The platform's extension point for file checkers.
pub const FILE_CHECKER_POINT: &str = "org.devlive.devforge.platform.fileChecker";
/// The method a checker answers.
pub const CHECK: &str = "check";
/// What a plugin sends when its findings are out of date though the files are not.
pub const RECHECK: &str = "files/check";
/// The most findings of one checker shown in a file.
pub const MAX_FINDINGS: usize = 1000;

#[derive(Debug, Default, Deserialize)]
struct Answer {
    #[serde(default)]
    findings: Vec<Finding>,
}

#[derive(Debug, Deserialize)]
struct Finding {
    line: usize,
    #[serde(default)]
    column: Option<usize>,
    #[serde(default)]
    length: Option<usize>,
    #[serde(default)]
    severity: Option<Severity>,
    #[serde(default)]
    message: String,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    params: Map<String, Value>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    code: Option<String>,
}

/// A checker extension of `plugin`.
pub fn checker_def(plugin: &PluginId, payload: &Value) -> Result<ProviderDef> {
    file_provider(FILE_CHECKER_POINT, plugin, payload)
}

/// An open file that checkers look at.
#[derive(Debug, Clone)]
struct Checked {
    project: PathBuf,
    /// Counts its checks: only the newest one's findings are shown.
    round: u64,
}

pub struct FileCheckers {
    documents: Arc<Documents>,
    decorations: Arc<Decorations>,
    /// The messages findings name by key.
    translations: Arc<Translations>,
    defs: RwLock<Vec<ProviderDef>>,
    caller: OnceLock<Box<Caller>>,
    open: Mutex<HashMap<DocumentId, Checked>>,
}

impl std::fmt::Debug for FileCheckers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileCheckers")
            .field("defs", &self.defs)
            .finish_non_exhaustive()
    }
}

fn layer(def: &ProviderDef) -> String {
    format!("checker:{}/{}", def.plugin, def.language)
}

impl FileCheckers {
    pub fn new(
        documents: Arc<Documents>,
        decorations: Arc<Decorations>,
        translations: Arc<Translations>,
    ) -> Arc<Self> {
        Arc::new(Self {
            documents,
            decorations,
            translations,
            defs: RwLock::default(),
            caller: OnceLock::new(),
            open: Mutex::default(),
        })
    }

    /// How checkers' code is reached; set once.
    pub fn set_caller(
        &self,
        caller: impl Fn(&PluginId, &str, &str, &Value) -> Result<Value> + Send + Sync + 'static,
    ) {
        let _ = self.caller.set(Box::new(caller));
    }

    pub fn add(&self, def: ProviderDef) {
        self.defs
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .push(def);
    }

    /// Forgets the checkers of `plugin` and what they found.
    pub fn remove_plugin(&self, plugin: &PluginId) {
        let mut defs = self.defs.write().unwrap_or_else(|p| p.into_inner());
        for def in defs.iter().filter(|d| &d.plugin == plugin) {
            for id in lock(&self.open).keys() {
                self.decorations.clear(*id, &layer(def));
            }
        }
        defs.retain(|d| &d.plugin != plugin);
    }

    /// Checks files as they are opened and saved; `project_of` names a window's project.
    pub fn follow(
        self: &Arc<Self>,
        project_of: impl Fn(&str) -> Option<PathBuf> + Send + Sync + 'static,
    ) {
        let this = Arc::downgrade(self);
        self.documents.on_opened(move |window, snapshot| {
            if let (Some(this), Some(project)) = (this.upgrade(), project_of(window)) {
                let first = Checked { project, round: 0 };
                lock(&this.open).entry(snapshot.id).or_insert(first);
                this.check_later(snapshot.id);
            }
        });
        let this = Arc::downgrade(self);
        self.documents.on_saved(move |path| {
            let Some(this) = this.upgrade() else {
                return;
            };
            let saved: Vec<DocumentId> = lock(&this.open)
                .keys()
                .copied()
                .filter(|id| {
                    this.documents
                        .manager()
                        .snapshot(*id)
                        .and_then(|s| s.path.to_local())
                        .is_some_and(|open| open == path)
                })
                .collect();
            for id in saved {
                this.check_later(id);
            }
        });
        let this = Arc::downgrade(self);
        self.documents.on_closed(move |id| {
            if let Some(this) = this.upgrade() {
                lock(&this.open).remove(&id);
            }
        });
    }

    /// Checks the open files `plugin` has a checker for again.
    pub fn check_again(self: &Arc<Self>, plugin: &PluginId) {
        let open: Vec<DocumentId> = lock(&self.open).keys().copied().collect();
        for id in open {
            let path = self.documents.manager().snapshot(id);
            let path = path.and_then(|s| s.path.to_local());
            if path.is_some_and(|p| self.checkers_of(&p).iter().any(|d| &d.plugin == plugin)) {
                self.check_later(id);
            }
        }
    }

    fn checkers_of(&self, path: &Path) -> Vec<ProviderDef> {
        self.defs
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|def| crate::structure::pick(std::slice::from_ref(def), path).is_some())
            .cloned()
            .collect()
    }

    fn check_later(self: &Arc<Self>, id: DocumentId) {
        let Some(snapshot) = self.documents.manager().snapshot(id) else {
            return;
        };
        let Some(path) = snapshot.path.to_local() else {
            return;
        };
        let checkers = self.checkers_of(&path);
        if checkers.is_empty() || snapshot.dirty {
            return;
        }
        let checked = {
            let mut open = lock(&self.open);
            let Some(checked) = open.get_mut(&id) else {
                return;
            };
            checked.round += 1;
            checked.clone()
        };
        let this = Arc::clone(self);
        let started = std::thread::Builder::new()
            .name("file-checker".into())
            .spawn(move || {
                for def in &checkers {
                    if let Err(error) = this.check(def, &checked, &snapshot, &path) {
                        tracing::warn!(plugin = %def.plugin, code = error.code(), %error, "a file was not checked");
                    }
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "a file was not checked");
        }
    }

    /// Has `def` check the file of `snapshot` and shows its findings, unless the text changed or
    /// a later check began meanwhile.
    fn check(
        &self,
        def: &ProviderDef,
        checked: &Checked,
        snapshot: &DocumentSnapshot,
        path: &Path,
    ) -> Result<()> {
        let Some(caller) = self.caller.get() else {
            return Ok(());
        };
        let args = json!({ "project": checked.project, "path": path });
        let answer = caller(&def.plugin, &def.implementation, CHECK, &args)?;
        let answer = parse(answer)?;
        let newest = lock(&self.open)
            .get(&snapshot.id)
            .is_some_and(|now| now.round == checked.round);
        let current = self.documents.manager().snapshot(snapshot.id);
        if !newest || current.is_none_or(|now| now.version != snapshot.version) {
            return Ok(());
        }
        if answer.findings.is_empty() {
            self.decorations.clear(snapshot.id, &layer(def));
            return Ok(());
        }
        let diagnostics = self.diagnostics(def, answer, &snapshot.text.to_string());
        self.decorations
            .set(snapshot, &layer(def), &[], &diagnostics)
    }

    /// Whether a checker looks at the file at `path`.
    pub fn takes(&self, path: &Path) -> bool {
        !self.checkers_of(path).is_empty()
    }

    /// What every checker finds in the file at `path`, `text` as it is on disk; checkers are
    /// reached through `call`, and one that fails leaves the others' findings.
    pub fn problems(
        &self,
        project: &Path,
        path: &Path,
        text: &str,
        call: &Call<'_>,
    ) -> Vec<ByteDiagnostic> {
        let args = json!({ "project": project, "path": path });
        self.checkers_of(path)
            .iter()
            .filter_map(|def| {
                let answer = call(&def.plugin, &def.implementation, CHECK, &args)
                    .and_then(parse)
                    .ok()?;
                Some(self.diagnostics(def, answer, text))
            })
            .flatten()
            .collect()
    }

    /// The findings of `def` in `text`, in words.
    fn diagnostics(&self, def: &ProviderDef, answer: Answer, text: &str) -> Vec<ByteDiagnostic> {
        let findings = answer.findings;
        let lines = line_ranges(text);
        let messages = if findings.iter().any(|f| f.key.is_some()) {
            self.translations.messages(&def.plugin)
        } else {
            Default::default()
        };
        findings
            .into_iter()
            .take(MAX_FINDINGS)
            .map(|finding| ByteDiagnostic {
                range: place(text, &lines, finding.line, finding.column, finding.length),
                severity: finding.severity.unwrap_or(Severity::Warning),
                message: match &finding.key {
                    Some(key) => with_params(messages.get(key).unwrap_or(key), &finding.params),
                    None => finding.message,
                },
                source: finding.source.or_else(|| Some(def.language.clone())),
                code: finding.code,
            })
            .collect()
    }
}

/// A checker's answer; nothing found when it does not check the file.
fn parse(answer: Value) -> Result<Answer> {
    let answer: Option<Answer> = serde_json::from_value(answer).map_err(|e| {
        devforge_base::Error::new("plugin.result.invalid").with("reason", e.to_string())
    })?;
    Ok(answer.unwrap_or_default())
}

/// `message` with the values of its `{name}` places; what plurals and choices it has stay as
/// they are written, for a model to read.
pub fn with_params(message: &str, params: &Map<String, Value>) -> String {
    params
        .iter()
        .fold(message.to_string(), |text, (name, value)| {
            let shown = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_string);
            text.replace(&format!("{{{name}}}"), &shown)
        })
}

/// The start and end of each line of `text`, without its line end.
fn line_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut start = 0;
    text.split('\n')
        .map(|line| {
            let range = (start, start + line.trim_end_matches('\r').len());
            start += line.len() + 1;
            range
        })
        .collect()
}

/// What a finding at `line` and `column` marks: `chars` characters or the word there, else what
/// the line says.
fn place(
    text: &str,
    lines: &[(usize, usize)],
    line: usize,
    column: Option<usize>,
    chars: Option<usize>,
) -> TextRange {
    let last = lines.len().saturating_sub(1);
    let (start, end) = lines[line.saturating_sub(1).min(last)];
    let words = &text[start..end];
    let from = start + (words.len() - words.trim_start().len());
    let at = column
        .and_then(|column| words.char_indices().nth(column.saturating_sub(1)))
        .map(|(offset, _)| start + offset)
        // At the first word without a length, the line is meant.
        .filter(|at| *at > from || chars.is_some());
    let marked = |start: usize, length: usize| {
        let size = |at: usize| TextSize::new(u32::try_from(at).unwrap_or(u32::MAX));
        TextRange::new(size(start), size(start + length))
    };
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    match at {
        Some(at) => {
            let rest = &text[at..end];
            let length = match chars {
                Some(chars) => rest
                    .char_indices()
                    .nth(chars)
                    .map_or(rest.len(), |(offset, _)| offset),
                None => rest.find(|c| !word(c)).unwrap_or(rest.len()),
            };
            let one = rest.chars().next().map_or(0, char::len_utf8);
            marked(at, length.max(one))
        }
        None => marked(from, words.trim().len()),
    }
}

#[cfg(test)]
#[path = "file_checkers_test.rs"]
mod tests;
