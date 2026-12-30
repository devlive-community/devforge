//! The agent without a window, for scripts and CI: `devforge agent [options] <task>` with what
//! the user has set up, and `devforge-server agent …` with a folder of its own. It is a window
//! that shows nothing: it asks the core what the agent's page would, and prints what became of
//! the task.
//!
//! Nobody is there to ask, so what may be done is said first: `--mode edit` lets the agent change
//! files, `--commands` lets it run commands and reach the network and MCP servers. Any other call
//! that wants leave is declined, which the agent is told. The confinement of commands, the policies
//! and the limits of the settings hold as they do in a window.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_protocol::{Client, INITIALIZE, Message, in_proc_pair, serve};
use devforge_settings::SecretStore;
use serde_json::{Value, json};

use crate::Core;
use crate::projects::{ProjectInfo, Shell};
use crate::startup::{self, Folders};

/// The first argument that asks for this.
pub const NAME: &str = "agent";
/// The label of the window that shows nothing.
const WINDOW: &str = "project-1";
/// The key of the model's service, for where nothing can be signed in to.
const KEY: &str = "DEVFORGE_AI_KEY";
/// How often an answer is given again: a call may be told of just before it waits for one.
const TRIES: u32 = 100;
const PAUSE: Duration = Duration::from_millis(50);
const NOT_ALLOWED: &str = "Nobody can be asked: this run has no window and was not allowed this. \
Go on without it, or say what is missing.";

const USAGE: &str = "\
Gives the agent a task and prints its answer.

  agent [options] <task>      the task, or - to read it from the input

  --project <folder>          the project; the current folder otherwise
  --mode <ask|plan|edit>      ask only reads (the default), edit changes files without asking
  --commands                  may also run commands, open web pages, and use MCP servers
  --model <provider/model>    instead of the one in the settings
  --goal <command>            what has to succeed before the task is done
  --session <number>          goes on with an earlier session
  --output <text|json|events> the answer, all about the run, or each step as a line of JSON

Ends with 0 when the task is done, 1 when it is not, and 2 for wrong options.";

/// How the run is printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Output {
    #[default]
    Text,
    Json,
    Events,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Asked {
    task: String,
    project: Option<PathBuf>,
    mode: Option<String>,
    commands: bool,
    model: Option<String>,
    goal: Option<String>,
    session: Option<i64>,
    output: Output,
    /// Only for the program that keeps a folder of its own.
    home: Option<PathBuf>,
    resources: Option<PathBuf>,
}

/// What `args` ask; none when they ask how it is used. Errors: what is wrong with them.
fn parse(args: &[String]) -> std::result::Result<Option<Asked>, String> {
    let mut asked = Asked::default();
    let mut words: Vec<&str> = Vec::new();
    let mut args = args.iter();
    let mut only_words = false;
    while let Some(arg) = args.next() {
        if only_words || !arg.starts_with("--") {
            words.push(arg);
            continue;
        }
        let mut value = || {
            let next = args.next().cloned();
            next.ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--" => only_words = true,
            "--help" => return Ok(None),
            "--commands" => asked.commands = true,
            "--project" => asked.project = Some(value()?.into()),
            "--home" => asked.home = Some(value()?.into()),
            "--resources" => asked.resources = Some(value()?.into()),
            "--model" => asked.model = Some(value()?),
            "--goal" => asked.goal = Some(value()?),
            "--mode" => {
                let mode = value()?;
                if !["ask", "plan", "edit"].contains(&mode.as_str()) {
                    return Err(format!("there is no mode {mode}"));
                }
                asked.mode = Some(mode);
            }
            "--session" => {
                let text = value()?;
                let number = text.parse();
                asked.session = Some(number.map_err(|_| format!("{text} is no session"))?);
            }
            "--output" => {
                asked.output = match value()?.as_str() {
                    "text" => Output::Text,
                    "json" => Output::Json,
                    "events" => Output::Events,
                    other => return Err(format!("there is no output {other}")),
                };
            }
            other => return Err(format!("there is no option {other}")),
        }
    }
    asked.task = words.join(" ").trim().to_string();
    if asked.task.is_empty() {
        return Err("there is no task".into());
    }
    if asked.mode.as_deref() != Some("edit") {
        for (option, given) in [
            ("--goal", asked.goal.is_some()),
            ("--commands", asked.commands),
        ] {
            if given {
                return Err(format!("{option} needs --mode edit"));
            }
        }
    }
    Ok(Some(asked))
}

/// The windowing system of a run nobody sits at.
#[derive(Debug)]
struct Nobody {
    project: PathBuf,
}

fn unavailable() -> Error {
    Error::new("shell.unavailable")
}

impl Shell for Nobody {
    fn pick_folder(&self) -> Option<PathBuf> {
        None
    }

    fn pick_file(&self, _directory: Option<&Path>) -> Option<PathBuf> {
        None
    }

    fn save_file(&self, _name: &str) -> Option<PathBuf> {
        None
    }

    fn show_project(&self, project: &ProjectInfo) -> Result<()> {
        if Path::new(&project.path) == self.project {
            return Ok(());
        }
        Err(unavailable())
    }

    fn project_of(&self, window: &str) -> Option<PathBuf> {
        (window == WINDOW).then(|| self.project.clone())
    }

    fn close_window(&self, _window: &str) -> Result<()> {
        Err(unavailable())
    }

    fn quit(&self) {}

    fn open_url(&self, _url: &str) -> Result<()> {
        Err(unavailable())
    }

    fn reveal(&self, _path: &Path) -> Result<()> {
        Err(unavailable())
    }

    fn trash(&self, paths: &[PathBuf]) -> Result<()> {
        trash::delete_all(paths)
            .map_err(|e| Error::new("file.trash-failed").with("reason", e.to_string()))
    }
}

/// The page's end of the core.
#[derive(Debug)]
struct Window {
    client: Client,
    heard: Receiver<(String, Value)>,
}

impl Window {
    fn open(core: &Arc<Core>) -> Result<Self> {
        let (page, host) = in_proc_pair();
        let (session, router) = core.session(WINDOW, &host);
        serve(host, session, router);
        let (tell, heard) = channel();
        let client = Client::new(
            page,
            Box::new(move |message| {
                if let Message::Notification { method, params } = message {
                    let _ = tell.send((method, params));
                }
            }),
        );
        client.request(
            INITIALIZE,
            json!({
                "protocolVersion": "1.0",
                "clientName": "agent-command",
                "clientVersion": env!("CARGO_PKG_VERSION"),
                "locale": "en",
            }),
            None,
        )?;
        Ok(Self { client, heard })
    }

    fn ask(&self, method: &str, params: Value) -> Result<Value> {
        self.client.request(method, params, None)
    }
}

/// The route `name` (`<provider>/<model>`) means among `providers`' ids: the provider by its
/// whole id or the end of it. Errors: `ai.command-model-unknown`.
fn route_of(name: &str, providers: &[String]) -> Result<Value> {
    let unknown = || {
        Error::new("ai.command-model-unknown")
            .with("model", name)
            .with("providers", providers.join(", "))
    };
    let (provider, model) = name.split_once('/').ok_or_else(unknown)?;
    let named = |id: &&String| *id == provider || id.rsplit('.').next() == Some(provider);
    let id = providers.iter().find(named).ok_or_else(unknown)?;
    if model.is_empty() {
        return Err(unknown());
    }
    Ok(json!({ "provider": id, "model": model }))
}

/// Signs in to the service of `route` with `key`, which is kept in memory only.
fn sign_in(core: &Core, window: &Window, route: &Value, key: &str) -> Result<()> {
    let id = route["provider"].as_str().unwrap_or_default();
    let provider = core.ai().provider(id)?;
    let host = match provider.hosts.first() {
        Some(host) => host.clone(),
        // One whose address the user sets takes the key for that.
        None => {
            let listed = window.ask("accounts/providers", json!({}))?;
            let host = listed.as_array().into_iter().flatten().find_map(|one| {
                let own = one["id"] == provider.id.as_str();
                own.then(|| one["host"].as_str().map(ToString::to_string))?
            });
            host.or_else(|| std::env::var("DEVFORGE_AI_HOST").ok())
                .ok_or_else(|| Error::new("ai.command-host-needed").with("provider", id))?
        }
    };
    window.ask(
        "accounts/call",
        json!({
            "provider": provider.id,
            "method": "tokenSignIn",
            "params": { "host": host, "token": key },
        }),
    )?;
    Ok(())
}

/// Whether a call that wants leave has it: what changes files in the mode for that, and what
/// runs something or reaches the network once commands are allowed. What only reads wants no
/// leave of its own: such a call is a question, or a spending limit that is reached, and those are
/// the user's to answer.
fn allowed(asked: &Asked, call: &Value) -> bool {
    match call["risk"].as_str() {
        Some("edit") => asked.mode.as_deref() == Some("edit"),
        Some("execute" | "network") => asked.commands,
        _ => false,
    }
}

/// A line about `step` for whoever watches the run; none for what is not worth one.
fn line_of(step: &Value) -> Option<String> {
    match step["kind"].as_str()? {
        "call" => {
            let input = &step["call"]["input"];
            let about = ["path", "command", "query", "url", "pattern", "name"]
                .iter()
                .find_map(|key| input[*key].as_str())
                .and_then(|text| text.lines().next())
                .unwrap_or_default();
            let name = step["call"]["name"].as_str()?;
            Some(format!("{name} {about}").trim_end().to_string())
        }
        "hook" if step["state"] == "failed" => {
            Some(format!("failed: {}", step["command"].as_str()?))
        }
        _ => None,
    }
}

/// Carries `asked` out in the project at `root`; whether the task got done.
fn carry_out(
    core: &Arc<Core>,
    root: &Path,
    asked: &Asked,
    key: Option<&str>,
    out: &mut impl Write,
) -> Result<bool> {
    let window = Window::open(core)?;
    let providers: Vec<String> = core.ai().providers().into_iter().map(|p| p.id).collect();
    let route = asked
        .model
        .as_deref()
        .map(|name| route_of(name, &providers))
        .transpose()?;
    if let Some(key) = key {
        let set = window.ask("aiAgent/routes", json!({ "workspace": root }))?;
        let route = route.as_ref().unwrap_or(&set["default"]);
        sign_in(core, &window, route, key)?;
    }
    let started = window.ask(
        "aiAgent/start",
        json!({
            "session": asked.session,
            "workspace": root,
            "text": asked.task,
            "mode": asked.mode.as_deref().unwrap_or("ask"),
            "route": route,
            "goal": asked.goal,
        }),
    )?;
    let session = started["session"].clone();
    let failed = |e: std::io::Error| Error::new("cli.io").with("reason", e.to_string());
    let mut declined = Vec::new();
    // Calls a command of the user's wants them asked about, whatever the options say.
    let mut held = std::collections::HashSet::new();
    let done = loop {
        let (method, params) = window
            .heard
            .recv()
            .map_err(|_| Error::new("ai.command-ended"))?;
        if params["session"] != session {
            continue;
        }
        if method == crate::ai_agent::DONE {
            break params;
        }
        if method != crate::ai_agent::STEP {
            continue;
        }
        let step = &params["step"];
        match asked.output {
            Output::Events => {
                writeln!(out, "{step}").map_err(failed)?;
                out.flush().map_err(failed)?;
            }
            Output::Text => {
                if let Some(line) = line_of(step) {
                    eprintln!("· {line}");
                }
            }
            Output::Json => {}
        }
        if step["kind"] == "held" {
            held.insert(step["id"].to_string());
        }
        if step["kind"] == "call" && step["decision"] == "ask" {
            let call = &step["call"];
            let mut params = json!({ "session": session, "call": call["id"], "answer": "approve" });
            if held.contains(&call["id"].to_string()) || !allowed(asked, call) {
                params["answer"] = json!("deny");
                params["reason"] = json!(NOT_ALLOWED);
                declined.push(json!({ "tool": call["name"], "input": call["input"] }));
            }
            for _ in 0..TRIES {
                if window.ask("aiAgent/approve", params.clone()).is_ok() {
                    break;
                }
                std::thread::sleep(PAUSE);
            }
        }
    };
    let opened = window.ask("aiAgent/open", json!({ "id": session }))?;
    let answer = opened["messages"]
        .as_array()
        .and_then(|all| all.iter().rfind(|message| message["role"] == "assistant"))
        .and_then(|message| serde_json::from_value::<devforge_ai::Message>(message.clone()).ok())
        .map(|message| message.text())
        .unwrap_or_default();
    let files = window.ask("aiAgent/review", json!({ "id": session }))?;
    let files: Vec<Value> = files
        .as_array()
        .into_iter()
        .flatten()
        .map(|file| json!({ "path": file["path"], "status": file["status"] }))
        .collect();
    let about = json!({
        "kind": "result",
        "session": session,
        "finish": done["finish"],
        "answer": answer,
        "error": done["error"],
        "turns": done["turns"],
        "usage": done["usage"],
        "files": files,
        "declined": declined,
    });
    match asked.output {
        Output::Text => {
            writeln!(out, "{answer}").map_err(failed)?;
            if !declined.is_empty() {
                eprintln!("{} calls were not allowed; see --help", declined.len());
            }
        }
        Output::Json => {
            let text = serde_json::to_string_pretty(&about).unwrap_or_default();
            writeln!(out, "{text}").map_err(failed)?;
        }
        Output::Events => writeln!(out, "{about}").map_err(failed)?,
    }
    let finished = done["finish"] == "done";
    if !finished {
        let error = serde_json::from_value::<Error>(done["error"].clone());
        match error {
            Ok(error) => eprintln!("agent: {error}"),
            Err(_) => eprintln!("agent: ended with {}", done["finish"]),
        }
    }
    Ok(finished)
}

/// Where a run keeps its things, and who keeps its secrets.
#[derive(Debug)]
pub struct Place {
    pub folders: Folders,
    pub secrets: Arc<dyn SecretStore>,
    pub version: String,
    /// Whether it has a folder of its own, which the options may name, and takes the key of the
    /// service from the environment as there is no sign-in to use.
    pub own: bool,
}

fn run(place: Place, mut asked: Asked) -> Result<bool> {
    let Place {
        mut folders,
        secrets,
        version,
        own,
    } = place;
    if own {
        if let Some(home) = asked.home.take() {
            folders.cache = Some(home.join("cache"));
            folders.config = Some(home.clone());
            folders.data = Some(home);
        }
        if let Some(resources) = asked.resources.take() {
            folders.resources = Some(resources);
        }
    }
    if asked.task == "-" {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| Error::new("cli.io").with("reason", e.to_string()))?;
        asked.task = text;
    }
    let project = asked.project.clone().unwrap_or_else(|| ".".into());
    let root = devforge_base::path::canonical(&project)
        .map_err(|_| Error::new("project.not-found").with("path", project.display().to_string()))?;
    let core = Arc::new(startup::start_core(
        &folders,
        startup::Application {
            version: &version,
            locales: crate::i18n::system_locales(),
            brief: true,
        },
        startup::open_store(&folders)?,
        Arc::new(Nobody {
            project: root.clone(),
        }),
        secrets,
    )?);
    core.projects().open(&root)?;
    let key = std::env::var(KEY).ok().filter(|key| own && !key.is_empty());
    let done = carry_out(&core, &root, &asked, key.as_deref(), &mut std::io::stdout());
    core.window_closed(WINDOW);
    core.exiting();
    done
}

/// Runs what `args`, those after [`NAME`], ask for at `place`.
pub fn main(place: impl FnOnce() -> Place, args: &[String]) -> ExitCode {
    let asked = match parse(args) {
        Ok(Some(asked)) => asked,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(wrong) => {
            eprintln!("agent: {wrong}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let place = place();
    if !place.own && (asked.home.is_some() || asked.resources.is_some()) {
        eprintln!("agent: --home and --resources are for devforge-server");
        return ExitCode::from(2);
    }
    let _log = devforge_log::init(&devforge_log::LogConfig {
        directory: place
            .folders
            .cache
            .as_ref()
            .map(|cache| cache.join("devforge").join("agent-logs")),
        stderr: false,
        ..devforge_log::LogConfig::default()
    });
    std::thread::spawn(devforge_base::programs::search_path);
    match run(place, asked) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("agent: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[path = "ai_command_test.rs"]
mod tests;
