//! The Jupyter plugin's own code: which kernels there are ([`kernels`]), and the one of each
//! notebook that is open ([`kernel`]). What a notebook says is the page's: it gives the code of
//! cells to run, and hears what the kernel answers.
//!
//! The page asks `open`, `close`, `kernels`, `choose`, `install`, `run`, `interrupt`, `restart`,
//! `stop`, `answer`, `complete`, `variables`, `check`, `define` and `export`, each with the notebook's `path`, and hears `kernel` (its
//! state), `said` (what a cell printed, that it is done…) and `installed`.

pub mod kernel;
pub mod kernels;
pub mod look;
pub mod message;
pub mod wire;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use devforge_base::{Error, Result, programs};
use devforge_native::chosen::{self, asked, detected};
use devforge_native::sdk::{self, REGISTRY, REGISTRY_TIMEOUT};
use devforge_process_sdk::{Cx, Host, Plugin, SETTINGS_CHANGED, TASK_CANCELLED, UiCaller};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::kernel::Said;

const WINDOW_CLOSED: &str = "platform.window.closed";
const OWN_PYTHON: &str = "jupyter.python";
const NAMES: &[&str] = &["python3", "python"];
/// The task that installs `ipykernel`.
const INSTALL: &str = "install";
const PAUSE: Duration = Duration::from_millis(100);
/// How much a kernel may say while nobody looks at its notebook; more is dropped.
const KEPT: usize = 5000;

/// A place that shows a notebook.
#[derive(Debug)]
struct View {
    id: String,
    window: String,
}

/// A notebook that is open, or whose kernel still runs.
#[derive(Debug, Default)]
struct Session {
    /// Who has it open; the first writes what the kernel says into the notebook.
    views: Vec<View>,
    kernel: Option<Arc<kernel::Kernel>>,
    /// `none`, `starting`, `idle`, `busy`, `failed` or `gone`.
    state: &'static str,
    /// The kernel it runs, or ran last.
    spec: Option<kernels::Kernel>,
    /// The kernel the user chose, by its id.
    choice: Option<String>,
    error: Option<Error>,
    /// The cells to run once the kernel started, with their code.
    queue: Vec<(String, String)>,
    /// Changes with every start and stop: what an earlier kernel still says is no news.
    turn: u64,
    /// What was said while nobody showed it.
    kept: Vec<Value>,
}

#[derive(Debug, Default)]
struct State {
    sessions: Mutex<HashMap<PathBuf, Session>>,
    /// The kernels of each project, found once.
    kernels: Mutex<HashMap<PathBuf, Vec<kernels::Kernel>>>,
    installing: Mutex<Option<Arc<Mutex<Child>>>>,
    /// Looks at code without running it, with the interpreter last asked for.
    look: Mutex<Option<(PathBuf, look::Look)>>,
}

#[derive(Debug, Clone, Default)]
pub struct JupyterPlugin(Arc<State>);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn told(outcome: Result<()>) {
    if let Err(error) = outcome {
        eprintln!("devforge-jupyter: {error}");
    }
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Asked {
    path: PathBuf,
    view: String,
    /// The kernel meant, by its id.
    id: String,
    /// What the notebook says of its kernel.
    language: String,
    spec: String,
    cells: Vec<Cell>,
    text: String,
    offset: usize,
    /// The index of the cell `offset` is in.
    at: usize,
    /// Where to write `text`.
    to: PathBuf,
    refresh: bool,
}

#[derive(Debug, Deserialize)]
struct Cell {
    cell: String,
    code: String,
}

impl Session {
    fn status(&self, path: &Path) -> Value {
        json!({
            "path": path,
            "state": if self.state.is_empty() { "none" } else { self.state },
            "kernel": self.spec,
            "error": self.error,
        })
    }

    /// The cells that run or wait.
    fn waiting(&self) -> Vec<String> {
        let running = self.kernel.iter().flat_map(|kernel| kernel.cells());
        running
            .chain(self.queue.iter().map(|(cell, _)| cell.clone()))
            .collect()
    }

    fn forget(&mut self) -> Option<Arc<kernel::Kernel>> {
        self.turn += 1;
        self.queue.clear();
        self.kernel.take()
    }
}

/// What `said` is for the page.
fn news(path: &Path, said: Said) -> Value {
    let mut news = match said {
        Said::Began { cell, count } => json!({ "kind": "began", "cell": cell, "count": count }),
        Said::Output {
            cell,
            output,
            display,
        } => {
            json!({ "kind": "output", "cell": cell, "output": output, "display": display })
        }
        Said::Changed { output, display } => {
            json!({ "kind": "changed", "output": output, "display": display })
        }
        Said::Cleared { cell, wait } => json!({ "kind": "cleared", "cell": cell, "wait": wait }),
        Said::Asks {
            cell,
            prompt,
            secret,
        } => {
            json!({ "kind": "asks", "cell": cell, "prompt": prompt, "secret": secret })
        }
        Said::Done { cell, status } => json!({ "kind": "done", "cell": cell, "status": status }),
        Said::Busy(_) | Said::Gone => json!({}),
    };
    news["path"] = json!(path);
    news
}

/// Offsets as the page counts them (UTF-16) and as kernels do (characters).
fn characters(text: &str, units: usize) -> usize {
    let mut at = 0;
    text.chars()
        .take_while(|c| {
            let before = at < units;
            at += c.len_utf16();
            before
        })
        .count()
}

fn units(text: &str, characters: usize) -> usize {
    text.chars().take(characters).map(char::len_utf16).sum()
}

/// A kernel's answer to what can be written in `code`, for the page.
fn completions(code: &str, answer: &Value) -> Value {
    let offset = |key: &str| {
        let at = answer[key].as_u64().and_then(|at| usize::try_from(at).ok());
        units(code, at.unwrap_or(0))
    };
    let (from, to) = (offset("cursor_start"), offset("cursor_end"));
    let typed = answer["metadata"]["_jupyter_types_experimental"].as_array();
    let kind = |text: &str| {
        let of = typed
            .iter()
            .copied()
            .flatten()
            .find(|item| item["text"] == text)?;
        Some(match of["type"].as_str()? {
            "instance" | "statement" => "variable",
            "param" => "parameter",
            other => other,
        })
    };
    let items = answer["matches"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    let items = items.map(
        |text| json!({ "label": text, "insert": text, "from": from, "to": to, "kind": kind(text) }),
    );
    items.collect()
}

/// Has the places in `found`, a cell's characters, count as the page does.
fn placed(found: &mut Value, cells: &[Cell]) {
    let index = found["cell"].as_u64().and_then(|n| usize::try_from(n).ok());
    let Some(cell) = index.and_then(|index| cells.get(index)) else {
        return;
    };
    found["cell"] = json!(cell.cell);
    for key in ["from", "to"] {
        let at = found[key].as_u64().and_then(|n| usize::try_from(n).ok());
        found[key] = json!(units(&cell.code, at.unwrap_or(0)));
    }
}

fn setting(host: &Host) -> Option<PathBuf> {
    let value = host.setting(OWN_PYTHON).ok().flatten()?;
    let path = value.as_str()?.trim();
    if path.is_empty() {
        return None;
    }
    chosen::chosen(Path::new(path), NAMES)
}

impl JupyterPlugin {
    fn tell(&self, host: &Host, path: &Path, session: &Session) {
        told(host.emit(None, "kernel", session.status(path)));
    }

    /// Passes `news` on to whoever shows the notebook, or keeps it until somebody does.
    fn pass(host: &Host, session: &mut Session, mut news: Value) {
        match session.views.first() {
            Some(view) => {
                news["view"] = json!(view.id);
                told(host.emit(None, "said", news));
            }
            None if session.kept.len() < KEPT => session.kept.push(news),
            None => {}
        }
    }

    /// Tells that `cells` do not run any more.
    fn abort(host: &Host, session: &mut Session, path: &Path, cells: Vec<String>) {
        for cell in cells {
            let status = "aborted".to_string();
            Self::pass(host, session, news(path, Said::Done { cell, status }));
        }
    }

    /// The kernels for the notebooks of `project`, found once unless `refresh`.
    fn kernels(&self, host: &Host, project: &Path, refresh: bool) -> Vec<kernels::Kernel> {
        if !refresh && let Some(known) = lock(&self.0.kernels).get(project) {
            return known.clone();
        }
        let ask = |method: &str, args: Value| {
            let kind = devforge_pythons::KIND;
            let mut args = args;
            args["kind"] = json!(kind);
            let answer = host.call_service(REGISTRY, method, args, REGISTRY_TIMEOUT);
            sdk::program(&answer.unwrap_or_default(), "python")
        };
        let environment = devforge_pythons::environment(project, project);
        let environment = environment.map(|environment| devforge_pythons::program(&environment));
        let preferred = [
            ask("bound", json!({ "project": project })),
            setting(host),
            environment.filter(|program| program.is_file()),
        ];
        let variable = |name: &str| std::env::var(name).ok();
        let all = devforge_pythons::all(&variable)
            .into_iter()
            .map(|(_, program)| program);
        let others: Vec<PathBuf> = ask("default", json!({})).into_iter().chain(all).collect();
        let preferred: Vec<PathBuf> = preferred.into_iter().flatten().collect();
        let specs = kernels::of_specs(&kernels::folders(&variable));
        let found = kernels::all(&preferred, &others, specs);
        lock(&self.0.kernels).insert(project.to_path_buf(), found.clone());
        found
    }

    /// The kernel a notebook gets: the user's choice, or the one that fits.
    fn fitting(&self, all: &[kernels::Kernel], asked: &Asked) -> Option<kernels::Kernel> {
        let choice = lock(&self.0.sessions)
            .get(&asked.path)
            .and_then(|s| s.choice.clone());
        let own = choice.and_then(|id| all.iter().find(|kernel| kernel.id == id));
        own.or_else(|| kernels::choose(all, &asked.language, &asked.spec))
            .cloned()
    }

    /// What the program that looks at code answers to `question` about the cells of `asked`;
    /// null for a notebook that is not in Python.
    fn look(&self, host: &Host, project: &Path, asked: &Asked, question: Value) -> Result<Value> {
        let all = self.kernels(host, project, false);
        let Some(kernel) = self.fitting(&all, asked) else {
            return Ok(Value::Null);
        };
        let program = kernel.argv.first().map(PathBuf::from).unwrap_or_default();
        let name = program.file_name().unwrap_or_default().to_string_lossy();
        // Some kernels start with a program that sets up an environment first.
        if kernel.language != kernels::PYTHON || !name.to_lowercase().starts_with("py") {
            return Ok(Value::Null);
        }
        let mut question = question;
        let cells: Vec<&str> = asked.cells.iter().map(|cell| cell.code.as_str()).collect();
        question["cells"] = json!(cells);
        let mut look = lock(&self.0.look);
        let (with, mut running) = match look.take() {
            Some((with, running)) if with == program => (with, running),
            _ => {
                let running = look::Look::start(&program)?;
                (program, running)
            }
        };
        // One that failed is not kept.
        let answer = running.ask(&question)?;
        *look = Some((with, running));
        Ok(answer)
    }

    /// Starts the notebook's kernel on a thread of its own, unless it runs or starts already.
    fn start(&self, host: &Host, project: &Path, asked: Asked) {
        let turn = {
            let mut sessions = lock(&self.0.sessions);
            let session = sessions.entry(asked.path.clone()).or_default();
            if session.kernel.is_some() || session.state == "starting" {
                return;
            }
            session.turn += 1;
            session.state = "starting";
            session.error = None;
            self.tell(host, &asked.path, session);
            session.turn
        };
        let (this, host, project) = (self.clone(), host.clone(), project.to_path_buf());
        std::thread::spawn(move || {
            let path = asked.path.clone();
            let started = this.begin(&host, &project, &asked, turn);
            let mut sessions = lock(&this.0.sessions);
            let Some(session) = sessions.get_mut(&path).filter(|s| s.turn == turn) else {
                // Stopped meanwhile; a kernel that started all the same ends here.
                drop(sessions);
                return drop(started);
            };
            match started {
                Ok(kernel) => {
                    let kernel = Arc::new(kernel);
                    session.kernel = Some(Arc::clone(&kernel));
                    session.state = "idle";
                    this.tell(&host, &path, session);
                    let queue = std::mem::take(&mut session.queue);
                    let failed = queue.into_iter().filter_map(|(cell, code)| {
                        kernel.run(&cell, &code).is_err().then_some(cell)
                    });
                    let failed = failed.collect();
                    Self::abort(&host, session, &path, failed);
                }
                Err(error) => {
                    session.state = "failed";
                    session.error = Some(error);
                    let waited = std::mem::take(&mut session.queue).into_iter();
                    let waited = waited.map(|(cell, _)| cell).collect();
                    Self::abort(&host, session, &path, waited);
                    this.tell(&host, &path, session);
                }
            }
        });
    }

    fn begin(
        &self,
        host: &Host,
        project: &Path,
        asked: &Asked,
        turn: u64,
    ) -> Result<kernel::Kernel> {
        let path = &asked.path;
        let all = self.kernels(host, project, false);
        let spec = self.fitting(&all, asked).ok_or_else(|| {
            let python = asked.language.is_empty() || asked.language == kernels::PYTHON;
            if python {
                Error::new("jupyter.python-missing")
            } else {
                Error::new("jupyter.kernel-missing").with("language", asked.language.clone())
            }
        })?;
        {
            let mut sessions = lock(&self.0.sessions);
            if let Some(session) = sessions.get_mut(path).filter(|s| s.turn == turn) {
                session.spec = Some(spec.clone());
                self.tell(host, path, session);
            }
        }
        if !spec.ready {
            return Err(if spec.language == kernels::PYTHON {
                Error::new("jupyter.ipykernel-missing").with("name", spec.name)
            } else {
                Error::new("jupyter.program-missing").with("name", spec.name)
            });
        }
        let current = |this: &Self| {
            let sessions = lock(&this.0.sessions);
            sessions
                .get(path)
                .is_some_and(|session| session.turn == turn)
        };
        let folder = path.parent().unwrap_or(project);
        let (this, to, of) = (self.clone(), host.clone(), path.clone());
        let listener = move |said| this.heard(&to, &of, turn, said);
        kernel::Kernel::start(&spec, folder, &|| !current(self), listener)
    }

    /// The kernel of `path` that started with `turn` said something.
    fn heard(&self, host: &Host, path: &Path, turn: u64, said: Said) {
        let mut sessions = lock(&self.0.sessions);
        let Some(session) = sessions.get_mut(path).filter(|s| s.turn == turn) else {
            return;
        };
        match said {
            Said::Busy(busy) => {
                let state = if busy { "busy" } else { "idle" };
                // What it says while it starts is about that.
                if session.kernel.is_some() && session.state != state {
                    session.state = state;
                    self.tell(host, path, session);
                }
            }
            Said::Gone => {
                let cells = session.waiting();
                let gone = session.forget();
                session.state = "gone";
                Self::abort(host, session, path, cells);
                self.tell(host, path, session);
                drop(sessions);
                std::thread::spawn(move || drop(gone));
            }
            said => {
                let done = matches!(said, Said::Done { .. });
                Self::pass(host, session, news(path, said));
                if done && session.views.is_empty() && session.waiting().is_empty() {
                    self.end(host, path, session);
                }
            }
        }
    }

    /// Ends the kernel of `session`, if it has one or one starts.
    fn end(&self, host: &Host, path: &Path, session: &mut Session) {
        let cells = session.waiting();
        let kernel = session.forget();
        session.state = "none";
        session.error = None;
        Self::abort(host, session, path, cells);
        self.tell(host, path, session);
        // It may take its time.
        std::thread::spawn(move || drop(kernel));
    }

    /// The views `gone` says do not show the notebook any more. A kernel nobody looks at ends
    /// once it has nothing to run.
    fn leave(&self, host: &Host, path: Option<&Path>, gone: impl Fn(&View) -> bool) {
        let mut sessions = lock(&self.0.sessions);
        for (of, session) in sessions.iter_mut() {
            let shown = !session.views.is_empty();
            if path.is_none_or(|path| path == of) {
                session.views.retain(|view| !gone(view));
            }
            if shown && session.views.is_empty() && session.waiting().is_empty() {
                self.end(host, of, session);
            }
        }
        sessions.retain(|_, s| {
            !s.views.is_empty() || s.kernel.is_some() || !s.kept.is_empty() || s.state == "starting"
        });
        if sessions.values().all(|session| session.views.is_empty()) {
            // It may be busy with an answer nobody waits for any more.
            let this = self.clone();
            std::thread::spawn(move || drop(lock(&this.0.look).take()));
        }
    }

    fn run(&self, host: &Host, project: &Path, mut asked: Asked) -> Result<()> {
        {
            let mut sessions = lock(&self.0.sessions);
            let session = sessions.entry(asked.path.clone()).or_default();
            let cells = std::mem::take(&mut asked.cells);
            // Whoever ran a cell last knows it, and writes what it prints.
            if let Some(at) = session.views.iter().position(|view| view.id == asked.view) {
                session.views[..=at].rotate_right(1);
            }
            if let Some(kernel) = &session.kernel {
                for Cell { cell, code } in &cells {
                    kernel.run(cell, code)?;
                }
                return Ok(());
            }
            session
                .queue
                .extend(cells.into_iter().map(|Cell { cell, code }| (cell, code)));
        }
        self.start(host, project, asked);
        Ok(())
    }

    /// Installs `ipykernel` for the interpreter at `python`, in a task of its own.
    fn install(&self, host: &Host, python: String) {
        if lock(&self.0.installing).is_some() {
            return;
        }
        let (this, host) = (self.clone(), host.clone());
        std::thread::spawn(move || {
            let params = json!({ "name": kernels::IPYKERNEL });
            let task = match host.start_task(INSTALL, "task.install", params, true) {
                Ok(task) => task,
                Err(error) => return told(Err(error)),
            };
            let installed = this.run_install(&python);
            *lock(&this.0.installing) = None;
            lock(&this.0.kernels).clear();
            let error = installed.err();
            told(match &error {
                None => task.succeed(),
                Some(error) => task.fail(error),
            });
            told(host.emit(None, "installed", json!({ "id": python, "error": error })));
        });
    }

    fn run_install(&self, python: &str) -> Result<()> {
        let failed = |reason: String| {
            Error::new("jupyter.install-failed")
                .with("name", kernels::IPYKERNEL)
                .with("reason", reason)
        };
        let mut command = kernels::install(python);
        command
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        programs::on_search_path(&mut command);
        programs::quiet(&mut command);
        let mut child = command.spawn().map_err(|e| failed(e.to_string()))?;
        let errors = child.stderr.take();
        let child = Arc::new(Mutex::new(child));
        *lock(&self.0.installing) = Some(Arc::clone(&child));
        let said = errors.map(|errors| std::io::read_to_string(errors).unwrap_or_default());
        let status = loop {
            let ended = lock(&child).try_wait();
            if let Some(status) = ended.map_err(|e| failed(e.to_string()))? {
                break status;
            }
            std::thread::sleep(PAUSE);
        };
        if status.success() {
            return Ok(());
        }
        if status.code().is_none() {
            return Err(Error::cancelled());
        }
        let said = said.unwrap_or_default();
        let lines = || said.lines().map(str::trim).filter(|line| !line.is_empty());
        let first = lines().find(|line| line.to_lowercase().starts_with("error"));
        Err(failed(
            first
                .or_else(|| lines().next_back())
                .unwrap_or_default()
                .to_string(),
        ))
    }
}

impl Plugin for JupyterPlugin {
    fn deactivate(&self, _cx: &Cx) -> Result<()> {
        lock(&self.0.look).take();
        let sessions = std::mem::take(&mut *lock(&self.0.sessions));
        std::thread::scope(|scope| {
            for session in sessions.into_values() {
                scope.spawn(move || drop(session));
            }
        });
        Ok(())
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        match topic {
            WINDOW_CLOSED => {
                let window = event["window"].as_str().unwrap_or_default();
                self.leave(cx, None, |view| view.window == window);
            }
            TASK_CANCELLED if event["key"] == INSTALL => {
                let running = lock(&self.0.installing).clone();
                if let Some(child) = running {
                    let _ = lock(&child).kill();
                }
            }
            SETTINGS_CHANGED => {
                let keys = event["keys"].as_array();
                if keys.is_some_and(|keys| keys.iter().any(|key| key == OWN_PYTHON)) {
                    lock(&self.0.kernels).clear();
                }
            }
            _ => {}
        }
    }

    fn call_extension(
        &self,
        _cx: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        if (implementation, method) != ("settings", "detect") {
            return Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method));
        }
        let all = devforge_pythons::all(&|name| std::env::var(name).ok());
        let all: Vec<PathBuf> = all.into_iter().map(|(_, program)| program).collect();
        // Those that can run notebooks first: the first is what is used.
        let mut kernels = kernels::all(&[], &all, Vec::new());
        kernels.sort_by_key(|kernel| !kernel.ready);
        let all: Vec<PathBuf> = kernels.into_iter().map(|kernel| kernel.id.into()).collect();
        let uses = asked(&args).and_then(|path| chosen::chosen(&path, NAMES));
        Ok(detected(&all, uses))
    }

    fn ui_request(&self, cx: &Cx, caller: &UiCaller, method: &str, params: Value) -> Result<Value> {
        let asked: Asked = parse(params)?;
        let path = asked.path.clone();
        let project = caller.project.clone();
        let project = project
            .or_else(|| path.parent().map(Path::to_path_buf))
            .unwrap_or_default();
        let kernel = || {
            lock(&self.0.sessions)
                .get(&path)
                .and_then(|s| s.kernel.clone())
        };
        match method {
            "open" => {
                let mut sessions = lock(&self.0.sessions);
                let session = sessions.entry(path.clone()).or_default();
                let window = caller.window.clone();
                session.views.push(View {
                    id: asked.view,
                    window,
                });
                let kept = std::mem::take(&mut session.kept);
                let mut status = session.status(&path);
                status["waiting"] = json!(session.waiting());
                status["kept"] = json!(kept);
                Ok(status)
            }
            "close" => {
                self.leave(cx, Some(&path), |view| view.id == asked.view);
                Ok(Value::Null)
            }
            "kernels" => {
                let all = self.kernels(cx, &project, asked.refresh);
                let fitting = self.fitting(&all, &asked).map(|kernel| kernel.id);
                Ok(json!({ "kernels": all, "chosen": fitting }))
            }
            "choose" => {
                let known = self.kernels(cx, &project, false);
                let spec = known.into_iter().find(|kernel| kernel.id == asked.id);
                let mut sessions = lock(&self.0.sessions);
                let session = sessions.entry(path.clone()).or_default();
                session.choice = Some(asked.id);
                self.end(cx, &path, session);
                session.spec = spec;
                self.tell(cx, &path, session);
                Ok(Value::Null)
            }
            "install" => {
                self.install(cx, asked.id);
                Ok(Value::Null)
            }
            "run" => self.run(cx, &project, asked).map(|()| Value::Null),
            "restart" => {
                if let Some(session) = lock(&self.0.sessions).get_mut(&path) {
                    self.end(cx, &path, session);
                }
                self.start(cx, &project, asked);
                Ok(Value::Null)
            }
            "stop" => {
                if let Some(session) = lock(&self.0.sessions).get_mut(&path) {
                    self.end(cx, &path, session);
                }
                Ok(Value::Null)
            }
            "interrupt" => {
                match kernel() {
                    Some(kernel) => kernel.interrupt()?,
                    // It only starts yet.
                    None => {
                        if let Some(session) = lock(&self.0.sessions).get_mut(&path) {
                            self.end(cx, &path, session);
                        }
                    }
                }
                Ok(Value::Null)
            }
            "answer" => {
                let kernel = kernel().ok_or_else(|| Error::new("jupyter.not-running"))?;
                kernel.answer(&asked.text).map(|()| Value::Null)
            }
            "complete" => {
                let offset = characters(&asked.text, asked.offset);
                let answer = kernel().and_then(|kernel| kernel.complete(&asked.text, offset));
                Ok(answer.map_or_else(|| json!([]), |a| completions(&asked.text, &a)))
            }
            // Null when they cannot be told now: a cell runs, or the kernel is not Python.
            "variables" => Ok(kernel()
                .and_then(|kernel| kernel.variables())
                .unwrap_or_default()),
            "check" => {
                let mut found = self.look(cx, &project, &asked, json!({ "ask": "check" }))?;
                for problem in found.as_array_mut().into_iter().flatten() {
                    placed(problem, &asked.cells);
                }
                Ok(found)
            }
            "define" => {
                let code = asked.cells.get(asked.at).map_or("", |cell| &cell.code);
                let question = json!({
                    "ask": "define", "cell": asked.at, "at": characters(code, asked.offset),
                    // Not there: the notebook's code as a file beside it.
                    "path": path.with_extension("ipynb.py"), "project": project,
                });
                let mut found = self.look(cx, &project, &asked, question)?;
                if found["missing"].is_string() {
                    return Err(Error::new("jupyter.jedi-missing"));
                }
                if found["path"].is_null() {
                    placed(&mut found, &asked.cells);
                }
                Ok(found)
            }
            "export" => {
                std::fs::write(&asked.to, &asked.text).map_err(|e| {
                    Error::new("jupyter.export-failed")
                        .with("path", asked.to.display().to_string())
                        .with("reason", e.to_string())
                })?;
                Ok(Value::Null)
            }
            _ => Err(Error::new("plugin.ui-request.unsupported").with("method", method)),
        }
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
