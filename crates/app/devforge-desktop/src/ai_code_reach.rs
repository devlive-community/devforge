//! How the agent's code tools (see [`crate::ai_code_tools`]) reach the language services and
//! runs: through a window that shows the project, a file no editor shows being borrowed out of
//! sight for as long as it is asked about (see [`Documents::borrow_file`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use devforge_base::{CancellationToken, Error, Result};
use devforge_core::DocumentId;
use serde_json::{Value, json};

use crate::ai_code_tools::{Code, Declared, Direction, Question, Report, Start};
use crate::ai_ide_tools::{Apply, Ide, Problem};
use crate::decorations::Decorations;
use crate::documents::Documents;
use crate::executions::Executions;
use crate::formatters::Formatters;
use crate::i18n::Translations;
use crate::language_servers::{Hierarchy, LanguageServers};
use crate::projects::Shell;
use crate::run_configurations::{BuildAction, COMMAND_TYPE, Configuration};
use crate::sessions::{Windows, lock};

/// How long a language server may take to start before it is asked. Those of large projects take
/// minutes, in which there is other work to do.
const READY: Duration = Duration::from_secs(30);
/// How long after a wait in vain others for the same project and kind of file do not wait.
const NOT_AGAIN: Duration = Duration::from_secs(180);
/// How long a file's problems are waited for.
const PROBLEMS: Duration = Duration::from_secs(20);
/// The same right after a change, which should not hold the agent up.
const PROBLEMS_SOON: Duration = Duration::from_secs(6);
/// A server may tell problems in parts: how long none must come after the first.
const QUIET: Duration = Duration::from_millis(700);
const TICK: Duration = Duration::from_millis(50);
/// How many types or methods of a name are looked under.
const ROOTS: usize = 5;

/// The services of the IDE the tools use, none of them kept alive by the tools.
#[derive(Clone)]
pub struct Links {
    pub documents: Weak<Documents>,
    pub servers: Weak<LanguageServers>,
    pub executions: Weak<Executions>,
    pub decorations: Weak<Decorations>,
    pub translations: Weak<Translations>,
    pub windows: Weak<Windows>,
    pub formatters: Weak<Formatters>,
    pub shell: Arc<dyn Shell>,
    /// Tells the problems shown in an open file.
    pub ide: Arc<Ide>,
    /// Until when no one waits for a server again, by project and kind of file.
    pub waited: Arc<Mutex<HashMap<(PathBuf, String), Instant>>>,
}

impl Links {
    /// The services, while they are there. Errors: `ai.tool-unavailable`.
    fn reach(&self) -> Result<Reach> {
        let gone = || Error::new("ai.tool-unavailable");
        Ok(Reach {
            documents: self.documents.upgrade().ok_or_else(gone)?,
            servers: self.servers.upgrade().ok_or_else(gone)?,
            executions: self.executions.upgrade().ok_or_else(gone)?,
            decorations: self.decorations.upgrade().ok_or_else(gone)?,
            translations: self.translations.upgrade().ok_or_else(gone)?,
            windows: self.windows.upgrade().ok_or_else(gone)?,
            formatters: self.formatters.upgrade().ok_or_else(gone)?,
            shell: Arc::clone(&self.shell),
            ide: Arc::clone(&self.ide),
            waited: Arc::clone(&self.waited),
        })
    }

    /// What the tools are lent, `apply` applying their change sets.
    pub fn code(self, apply: Box<Apply>) -> Code {
        let links = self;
        let (ask, run, listed) = (links.clone(), links.clone(), links.clone());
        let (report, stop, format) = (links.clone(), links.clone(), links.clone());
        Code {
            ask: Box::new(move |root, file, offset, question, token| {
                ask.reach()?.ask(root, file, offset, question, token)
            }),
            run: Box::new(move |root, start, limit, token| {
                run.reach()?.run(root, start, limit, token)
            }),
            configurations: Box::new(move |root| {
                listed
                    .reach()
                    .map(|reach| reach.configurations(root))
                    .unwrap_or_default()
            }),
            report: Box::new(move |root, id| report.reach()?.report(root, id)),
            stop: Box::new(move |root, id| stop.reach()?.stop(root, id)),
            check: Box::new(move |root, file, patient, token| {
                links.reach()?.check(root, file, patient, token)
            }),
            apply,
            format: Box::new(move |file, text| format.reach()?.format(file, text)),
        }
    }
}

impl std::fmt::Debug for Links {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Links").finish_non_exhaustive()
    }
}

struct Reach {
    documents: Arc<Documents>,
    servers: Arc<LanguageServers>,
    executions: Arc<Executions>,
    decorations: Arc<Decorations>,
    translations: Arc<Translations>,
    windows: Arc<Windows>,
    formatters: Arc<Formatters>,
    shell: Arc<dyn Shell>,
    ide: Arc<Ide>,
    waited: Arc<Mutex<HashMap<(PathBuf, String), Instant>>>,
}

/// A file borrowed for as long as this lives.
struct Borrowed<'a> {
    documents: &'a Documents,
    id: DocumentId,
}

impl Drop for Borrowed<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.documents.give_back(self.id) {
            tracing::debug!(
                code = error.code(),
                "a file borrowed for the agent stays open"
            );
        }
    }
}

/// Waits until `done`, the time is up or the run is stopped; whether it was done.
fn wait(limit: Duration, token: &CancellationToken, mut done: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + limit;
    loop {
        if done() {
            return true;
        }
        if token.is_cancelled() || Instant::now() >= until {
            return false;
        }
        std::thread::sleep(TICK);
    }
}

impl Reach {
    fn window(&self, root: &Path) -> Result<String> {
        self.windows
            .labels()
            .into_iter()
            .find(|label| self.shell.project_of(label).as_deref() == Some(root))
            .ok_or_else(|| Error::new("ai.tool-no-window"))
    }

    /// Waits until the language server of `file` has started; whether it has. Where that took too
    /// long a moment ago, it is not waited for again.
    fn ready(&self, root: &Path, file: &Path, token: &CancellationToken) -> bool {
        let kind = file.extension().unwrap_or_default().to_string_lossy();
        let key = (root.to_path_buf(), kind.into_owned());
        let now = Instant::now();
        let waited = lock(&self.waited).get(&key).is_some_and(|t| *t > now);
        let limit = if waited { Duration::ZERO } else { READY };
        let ready = wait(limit, token, || !self.servers.starting(root, file));
        if !ready && !waited && !token.is_cancelled() {
            lock(&self.waited).insert(key, Instant::now() + NOT_AGAIN);
        }
        ready
    }

    fn borrow_file(&self, window: &str, file: &Path) -> Result<Borrowed<'_>> {
        let snapshot = self.documents.borrow_file(file)?;
        let borrowed = Borrowed {
            documents: &self.documents,
            id: snapshot.id,
        };
        self.servers.opened(window, &snapshot);
        Ok(borrowed)
    }

    /// Answers `question` about the name at UTF-16 `offset` of `file`.
    fn ask(
        &self,
        root: &Path,
        file: &Path,
        offset: usize,
        question: &Question,
        token: &CancellationToken,
    ) -> Result<Value> {
        let window = self.window(root)?;
        let borrowed = self.borrow_file(&window, file)?;
        if !self.ready(root, file, token) {
            return Err(if token.is_cancelled() {
                Error::cancelled()
            } else {
                Error::new("ai.tool-language-starting")
            });
        }
        // A server hears of a file just opened or changed a moment later.
        let mut answer = Err(Error::new("ai.tool-language-starting"));
        wait(Duration::from_secs(3), token, || {
            answer = self.asked(borrowed.id, offset, question);
            !matches!(&answer, Err(error) if error.code() == "language.outdated")
        });
        let mut answer = answer?;
        // The names a change set changes, where no language says so: in configurations.
        if let Some(set) = answer.get_mut("changeSet").filter(|set| set.is_object()) {
            self.servers.name_elsewhere(root, set, false);
        }
        // A plugin says why not with a key of its own words; the model gets the words.
        let plugin = answer["plugin"]
            .as_str()
            .map(devforge_base::PluginId::parse);
        if let Some(Ok(plugin)) = plugin {
            let words = self.translations.messages(&plugin);
            if let Some(words) = answer["problem"].as_str().and_then(|key| words.get(key)) {
                answer["problem"] = json!(words);
            }
            for fix in answer["fixes"].as_array_mut().into_iter().flatten() {
                let Some(title) = fix["title"].as_str().and_then(|key| words.get(key)) else {
                    continue;
                };
                let params = fix["params"].as_object().into_iter().flatten();
                let title = params.fold(title.clone(), |title, (name, value)| {
                    let value = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_string);
                    title.replace(&format!("{{{name}}}"), &value)
                });
                fix["title"] = json!(title);
            }
        }
        Ok(answer)
    }

    /// `text`, that of `file`, formatted by its formatter.
    fn format(&self, file: &Path, text: &str) -> Result<Option<String>> {
        let Some((plugin, formatted)) = self.formatters.formatted(file, 0, text)? else {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            return Err(Error::new("ai.tool-no-formatter").with("path", name.into_owned()));
        };
        if let Some(reason) = formatted.reason {
            let words = self.translations.messages(&plugin).remove(&reason);
            return Err(
                Error::new("ai.tool-format-refused").with("reason", words.unwrap_or(reason))
            );
        }
        Ok(formatted.text)
    }

    fn asked(&self, id: DocumentId, offset: usize, question: &Question) -> Result<Value> {
        let servers = &self.servers;
        let version = self.documents.get(id)?.version;
        match question {
            Question::Usages => servers.references(id, version, offset),
            Question::Declared(Declared::Definition) => servers.definition(id, version, offset),
            Question::Declared(Declared::Implementation) => {
                servers.implementation(id, version, offset)
            }
            Question::Declared(Declared::TypeDefinition) => {
                servers.type_definition(id, version, offset)
            }
            Question::Rename(name) => servers.rename(id, version, offset, name, false),
            Question::Move(folder) => {
                servers.move_to(id, version, offset, json!({ "folder": folder }))
            }
            Question::SafeDelete => servers.safe_delete(id, version, offset),
            Question::Inline => servers.inline(id, version, offset, true),
            Question::Fixes => servers.quick_fixes(id, version, offset),
            Question::Fix(fix) => servers.quick_fix(id, version, offset, fix),
            Question::Extract {
                end,
                into,
                name,
                all,
            } => servers.extract(id, version, (offset, *end), into, name, *all),
            Question::Hierarchy(direction) => {
                let (kind, towards) = match direction {
                    Direction::Callers => (Hierarchy::Call, "incoming"),
                    Direction::Callees => (Hierarchy::Call, "outgoing"),
                    Direction::Supertypes => (Hierarchy::Type, "supertypes"),
                    Direction::Subtypes => (Hierarchy::Type, "subtypes"),
                };
                let items = servers.hierarchy(kind, id, version, offset)?;
                let mut found = Vec::new();
                for item in items.as_array().into_iter().flatten().take(ROOTS) {
                    let provider = item["provider"].as_str().unwrap_or_default();
                    let under =
                        servers.hierarchy_children(kind, id, towards, provider, &item["data"])?;
                    found.push(json!({ "item": item, "under": under }));
                }
                Ok(Value::Array(found))
            }
        }
    }

    /// The problems of `file` once its languages have looked at it as it is now; `None` when
    /// none of them does. Waits for a server that is still starting only when `patient`.
    fn check(
        &self,
        root: &Path,
        file: &Path,
        patient: bool,
        token: &CancellationToken,
    ) -> Result<Option<Vec<Problem>>> {
        let shown = || (self.ide.problems)(file);
        let Ok(window) = self.window(root) else {
            return Ok(shown());
        };
        let open = self.documents.open_state(file).is_some();
        let borrowed = self.borrow_file(&window, file)?;
        let ready = if patient {
            self.ready(root, file, token)
        } else {
            !self.servers.starting(root, file)
        };
        if !ready {
            return Ok(if open { shown() } else { None });
        }
        let served = self.servers.serves(borrowed.id);
        if served {
            let told = || self.told(borrowed.id);
            let limit = if patient { PROBLEMS } else { PROBLEMS_SOON };
            // Nothing told within the time does not mean that there is nothing.
            if !wait(limit, token, || told().is_some()) {
                return Ok(if open { shown() } else { None });
            }
            let mut last = told();
            let mut since = Instant::now();
            wait(limit, token, || {
                let now = told();
                if now != last {
                    last = now;
                    since = Instant::now();
                }
                since.elapsed() >= QUIET
            });
        }
        let problems = shown().unwrap_or_default();
        Ok((served || open || !problems.is_empty()).then_some(problems))
    }

    /// What servers told of document `id` as it is now; `None` before they did.
    fn told(&self, id: DocumentId) -> Option<usize> {
        let version = self.documents.get(id).ok()?.version;
        let layers = self.decorations.get(id);
        let told: Vec<_> = layers
            .iter()
            .filter(|l| l.layer.starts_with("lsp:") && l.version == version)
            .collect();
        (!told.is_empty()).then(|| told.iter().map(|l| l.diagnostics.len()).sum())
    }

    /// The names and types of the run configurations of the project at `root`.
    fn configurations(&self, root: &Path) -> Vec<(String, String)> {
        let listing = self.executions.listing(root);
        listing
            .configurations
            .into_iter()
            .chain(listing.temporary)
            .map(|c| (c.name, c.kind))
            .collect()
    }

    /// Starts `start` in a window of the project and follows it for `limit`.
    fn run(
        &self,
        root: &Path,
        start: &Start,
        limit: Duration,
        token: &CancellationToken,
    ) -> Result<Report> {
        let window = self.window(root)?;
        let summary = match start {
            Start::Configuration(name) => self.executions.start(&window, name, false, &[])?,
            Start::Command { line, sandbox } => {
                let (program, arguments) = crate::ai_sandbox::command(root, line, *sandbox)?;
                let configuration = Configuration {
                    // A name has one line.
                    name: line.split_whitespace().collect::<Vec<_>>().join(" "),
                    kind: COMMAND_TYPE.into(),
                    options: json!({ "program": program, "arguments": arguments }),
                    ..Configuration::default()
                };
                self.executions.start_temporary(&window, configuration)?
            }
            Start::Build => self.executions.make(&window, BuildAction::Build, None)?,
            Start::Check => self.executions.make(&window, BuildAction::Check, None)?,
            Start::Tests { path, text, line } => {
                let place = self
                    .executions
                    .places(&window, path, text)?
                    .into_iter()
                    .find(|p| p.tests && line.is_none_or(|line| p.line == line))
                    .ok_or_else(|| {
                        Error::new("ai.tool-no-tests").with("path", path.display().to_string())
                    })?;
                let kind = Some(place.kind.as_str());
                self.executions
                    .start_here(&window, path, text, place.line, kind, false)?["execution"]
                    .clone()
            }
        };
        let id = summary["id"].as_u64().unwrap_or_default();
        let ended = wait(limit, token, || {
            self.report(root, id).map_or(true, |report| !report.running)
        });
        // A program may be meant to run on; what checks the code is not.
        let goes_on = matches!(start, Start::Configuration(_) | Start::Command { .. });
        if !ended && (token.is_cancelled() || !goes_on) {
            self.executions.stop(id)?;
            let never = CancellationToken::new();
            wait(Duration::from_secs(10), &never, || {
                self.report(root, id).map_or(true, |report| !report.running)
            });
        }
        self.report(root, id)
    }

    /// How run `id` of the project at `root` stands. Errors: `run.execution.unknown`.
    fn report(&self, root: &Path, id: u64) -> Result<Report> {
        let window = self.window(root)?;
        let summary = self
            .executions
            .list(&window)
            .into_iter()
            .find(|e| e["id"].as_u64() == Some(id))
            .ok_or_else(|| Error::new("run.execution.unknown").with("execution", id))?;
        let state = summary["state"].as_str().unwrap_or_default();
        let output = self.executions.output(id)?;
        let tests = self.executions.tests(id)?;
        let error: Option<Error> = serde_json::from_value(summary["error"].clone()).ok();
        Ok(Report {
            id,
            name: summary["name"].as_str().unwrap_or_default().to_string(),
            running: !matches!(state, "exited" | "failed"),
            stopped: summary["stopped"].as_bool().unwrap_or_default(),
            exit_code: summary["exitCode"].as_i64(),
            error: error.map(|error| error.to_string()),
            output: output["chunks"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|chunk| chunk["text"].as_str())
                .collect(),
            tests: serde_json::from_value(tests["nodes"].clone()).unwrap_or_default(),
        })
    }

    fn stop(&self, root: &Path, id: u64) -> Result<()> {
        // Only a run of this project.
        self.report(root, id)?;
        self.executions.stop(id)
    }
}

#[cfg(test)]
#[path = "ai_code_reach_test.rs"]
mod tests;
