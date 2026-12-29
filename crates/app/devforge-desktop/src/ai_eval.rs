//! The agent's evaluation: each case under `evals/` is a sample project, a task and what the
//! project must look like afterwards. A case runs the real agent loop with the real tools on a
//! copy of its project; the model is a recording (`replay.json`), so the run costs nothing and
//! is the same each time. `cargo xtask ai-eval` runs every case and reports success, turns and
//! tokens; a change to the prompts or the tools' descriptions must still pass.
//!
//! A case (`case.toml`):
//!
//! ```toml
//! task = "Rename hello to greet and update its callers."
//! mode = "edit"            # optional; the most the policy allows otherwise
//! [[expect]]
//! file = "src/greet.js"
//! contains = ["function greet("]
//! lacks = ["hello"]
//! [[expect]]
//! file = "notes.txt"
//! absent = true
//! ```
//!
//! `calls = ["investigate"]` names tools the run has to use, for cases about how it works, and
//! `rereads = 4` how many files it may read that agents of its own have read for it.
//!
//! A case whose task needs building or testing also names what may be run, and is checked by
//! running it:
//!
//! ```toml
//! needs = ["node"]              # programs without which the case is left out
//! commands = ["node --test"]    # the only ones the agent can run, word for word
//! [[run]]
//! with = "hidden"               # a folder of the case, copied over the project first
//! command = "node --test"
//! fails = false                 # optional; whether it has to fail
//! ```
//!
//! A recording (`replay.json`) answers the agent's requests in order, one turn each:
//! `{"turns": [{"sees": "…", "text": "…", "calls": [{"name": "…", "input": {…}}],
//! "usage": {"input": 0, "output": 0}}]}`. `sees` is text the request must hold (a tool's
//! answer, say): when the agent's run went elsewhere the recording no longer fits, and the case
//! fails rather than replaying nonsense. A run that asks for more turns than recorded fails too.
//!
//! The calls the agent asks the user about are approved: the case measures what the agent does,
//! not the user.
//!
//! `cargo xtask ai-eval --live <provider> <model>` gives the same tasks to a real model
//! ([`run_live`]) and keeps what it did as a recording. Such a run costs what the model costs, so
//! it ends once it took its budget of tokens. Nobody watches it, so only cases that name commands
//! offer them, and those, which run what the model wrote, are confined to the project and have
//! no network; where they cannot be, these cases are left out.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_ai::agent::{Risk, ToolSpec};
use devforge_ai::{
    AgentMode, Ai, Answer, Backend, Block, Delta, ModelInfo, ProviderDef, Request, RetryPolicy,
    Route, Sandbox, StopReason, Usage,
};
use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_refactor::Files;
use devforge_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai_agent::{Agents, ApprovalPolicies, Task};
use crate::ai_context::AiContext;
use crate::ai_egress::{Egress, ROLES};
use crate::ai_ide_tools::Ide;
use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx};
use crate::settings::SettingsService;

/// How long a case may run.
const CASE_TIMEOUT: Duration = Duration::from_secs(180);
const LIVE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const RUN_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub task: String,
    #[serde(default)]
    pub mode: Option<AgentMode>,
    #[serde(default)]
    pub expect: Vec<Expect>,
    /// Tools the run has to use.
    #[serde(default)]
    pub calls: Vec<String>,
    /// How many files the run may read that agents of its own have read for it.
    #[serde(default)]
    pub rereads: Option<usize>,
    /// Programs the case cannot do without.
    #[serde(default)]
    pub needs: Vec<String>,
    /// The commands the agent can run.
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub run: Vec<Run>,
}

/// A command that shows whether the project works afterwards.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub command: String,
    /// The folder of the case that is copied over the project first.
    #[serde(default)]
    pub with: Option<String>,
    #[serde(default)]
    pub fails: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    pub file: String,
    #[serde(default)]
    pub contains: Vec<String>,
    #[serde(default)]
    pub lacks: Vec<String>,
    #[serde(default)]
    pub equals: Option<String>,
    #[serde(default)]
    pub absent: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Call {
    pub name: String,
    #[serde(default)]
    pub input: Value,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sees: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<Call>,
    /// Whether it is a turn of an agent the run asked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sub: bool,
    #[serde(default)]
    pub usage: Usage,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Recording {
    pub turns: Vec<Turn>,
}

/// What a case came to.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub case: String,
    pub passed: bool,
    /// Whether it could not be run here.
    pub skipped: bool,
    pub finish: String,
    pub turns: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub failures: Vec<String>,
}

/// The text a request ends with: its last message's text and tool answers.
fn last_text(request: &Request) -> String {
    request
        .messages
        .last()
        .map(|message| {
            message
                .content
                .iter()
                .filter_map(|block| match block {
                    Block::Text { text, .. } => Some(text.clone()),
                    Block::ToolResult { content, .. } => Some(content.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// Answers each request with the next recorded turn.
#[derive(Debug)]
pub struct Replay {
    turns: Vec<Turn>,
    next: AtomicUsize,
    /// What went wrong, for the report.
    trouble: Mutex<Option<String>>,
}

impl Replay {
    pub fn new(recording: Recording) -> Self {
        Self {
            turns: recording.turns,
            next: AtomicUsize::new(0),
            trouble: Mutex::new(None),
        }
    }

    fn fail(&self, why: String) -> Error {
        *self.trouble.lock().expect("trouble") = Some(why.clone());
        Error::new("eval.replay-diverged").with("reason", why)
    }
}

impl Backend for Replay {
    fn stream(
        &self,
        _provider: &ProviderDef,
        _model: &str,
        request: &Request,
        _token: &CancellationToken,
        sink: &mut dyn FnMut(Delta),
    ) -> Result<()> {
        let at = self.next.fetch_add(1, Ordering::SeqCst);
        let Some(turn) = self.turns.get(at) else {
            return Err(self.fail(format!(
                "the agent asked for turn {}, past the recording",
                at + 1
            )));
        };
        if let Some(sees) = &turn.sees {
            let text = last_text(request);
            if !text.contains(sees.as_str()) {
                return Err(self.fail(format!(
                    "turn {} expected the request to hold {sees:?}, it held {:?}",
                    at + 1,
                    text.chars().take(300).collect::<String>()
                )));
            }
        }
        sink(Delta::Start {
            model: "replay".into(),
        });
        let mut index = 0;
        if !turn.text.is_empty() {
            sink(Delta::Text {
                index,
                text: turn.text.clone(),
            });
            sink(Delta::BlockEnd { index });
            index += 1;
        }
        for (n, call) in turn.calls.iter().enumerate() {
            sink(Delta::ToolUseStart {
                index,
                id: format!("t{}c{n}", at + 1),
                name: call.name.clone(),
            });
            sink(Delta::ToolInput {
                index,
                json: call.input.to_string(),
            });
            sink(Delta::BlockEnd { index });
            index += 1;
        }
        sink(Delta::Usage { usage: turn.usage });
        sink(Delta::Stop {
            reason: if turn.calls.is_empty() {
                StopReason::EndTurn
            } else {
                StopReason::ToolUse
            },
        });
        Ok(())
    }
}

/// Hands each request to a real model and keeps its answers.
struct Live {
    ai: Arc<Ai>,
    route: Route,
    turns: Mutex<Vec<Turn>>,
    /// The tokens all cases may still take.
    left: Arc<AtomicU64>,
    trouble: Mutex<Option<String>>,
}

impl Backend for Live {
    fn stream(
        &self,
        _provider: &ProviderDef,
        _model: &str,
        request: &Request,
        token: &CancellationToken,
        sink: &mut dyn FnMut(Delta),
    ) -> Result<()> {
        let fail = |error: Error| {
            *self.trouble.lock().expect("trouble") = Some(error.to_string());
            error
        };
        if self.left.load(Ordering::SeqCst) == 0 {
            return Err(fail(Error::new("eval.budget-spent")));
        }
        let response = self
            .ai
            .run(&self.route, request, token, &mut |delta| {
                sink(delta.clone())
            })
            .map_err(fail)?;
        let usage = response.usage;
        let took = usage.input + usage.output + usage.cache_read + usage.cache_write;
        let _ = self
            .left
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                Some(left.saturating_sub(took))
            });
        let mut turn = Turn {
            usage,
            sub: is_sub(request),
            ..Turn::default()
        };
        for block in response.message.content {
            match block {
                Block::Text { text, .. } => turn.text.push_str(&text),
                Block::ToolUse { name, input, .. } => turn.calls.push(Call { name, input }),
                _ => {}
            }
        }
        self.turns.lock().expect("turns").push(turn);
        Ok(())
    }
}

/// Files on disk, for change sets.
struct Disk;

fn io(error: &std::io::Error) -> Error {
    Error::new("eval.io").with("reason", error.to_string())
}

impl Files for Disk {
    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }
    fn write(&mut self, path: &Path, text: &str) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io(&e))?;
        }
        std::fs::write(path, text).map_err(|e| io(&e))
    }
    fn rename(&mut self, from: &Path, to: &Path) -> Result<()> {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io(&e))?;
        }
        std::fs::rename(from, to).map_err(|e| io(&e))
    }
    fn delete(&mut self, path: &Path) -> Result<()> {
        std::fs::remove_file(path).map_err(|e| io(&e))
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// What is wrong with `root` against `expect`.
pub fn check(root: &Path, expect: &[Expect]) -> Vec<String> {
    let mut failures = Vec::new();
    for want in expect {
        let text = std::fs::read_to_string(root.join(&want.file)).ok();
        match (&text, want.absent) {
            (Some(_), true) => failures.push(format!("{} should not exist", want.file)),
            (None, false) => failures.push(format!("{} is missing", want.file)),
            _ => {}
        }
        let Some(text) = text else { continue };
        if let Some(equals) = &want.equals
            && text.trim_end() != equals.trim_end()
        {
            failures.push(format!("{} is not as expected", want.file));
        }
        for part in &want.contains {
            if !text.contains(part.as_str()) {
                failures.push(format!("{} lacks {part:?}", want.file));
            }
        }
        for part in &want.lacks {
            if text.contains(part.as_str()) {
                failures.push(format!("{} still holds {part:?}", want.file));
            }
        }
    }
    failures
}

/// The terminal, for the commands a case names.
struct Listed {
    terminal: crate::ai_ide_tools::TerminalCommand,
    commands: Vec<String>,
}

impl AgentTool for Listed {
    fn spec(&self) -> ToolSpec {
        let mut spec = self.terminal.spec();
        spec.def.description.push_str(&format!(
            " Here you can run only these, exactly as written: {}",
            self.commands.join("; ")
        ));
        spec
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let asked = value["command"].as_str().unwrap_or_default().trim();
        if self.commands.iter().any(|command| command == asked) {
            self.terminal.run(cx, value)
        } else {
            Err(Error::new("eval.command-not-listed").with("command", asked))
        }
    }
}

/// Whether `program` is there.
fn has(program: &str) -> bool {
    std::process::Command::new(program)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Runs the commands of `case` in `root` and tells which did not end as they should.
fn try_out(dir: &Path, root: &Path, case: &Case, sandbox: Sandbox) -> Result<Vec<String>> {
    let mut failures = Vec::new();
    for run in &case.run {
        if let Some(with) = &run.with {
            copy_dir(&dir.join(with), root).map_err(|e| io(&e))?;
        }
        let token = CancellationToken::new();
        let ran = crate::ai_ide_tools::run_line(
            root,
            &run.command,
            &sandbox.into(),
            RUN_TIMEOUT,
            &token,
        )?;
        let worked = ran.status.is_some_and(|status| status.success());
        if ran.status.is_none() || worked == run.fails {
            let with = run.with.as_deref().unwrap_or("the project");
            let told = ran.told(RUN_TIMEOUT, &token);
            let end: Vec<&str> = told.lines().rev().take(20).collect();
            let end: Vec<&str> = end.into_iter().rev().collect();
            failures.push(format!(
                "{} with {with} should {}: {}",
                run.command,
                if run.fails { "fail" } else { "work" },
                end.join("\n")
            ));
        }
    }
    Ok(failures)
}

fn agents(
    backend: Arc<dyn Backend>,
    commands: &[String],
    sandbox: Sandbox,
) -> Result<(Arc<Agents>, Arc<SettingsService>)> {
    let platform = PluginId::parse(crate::i18n::PLATFORM)?;
    let settings = Arc::new(SettingsService::new(&platform, None)?);
    let store = Arc::new(Store::in_memory()?);
    let egress = Arc::new(Egress::new(Arc::clone(&settings), Arc::clone(&store))?);
    // A real model's service is asked again by its own `Ai`.
    let ai = Arc::new(Ai::new(backend).with_retry(RetryPolicy {
        attempts: 1,
        ..RetryPolicy::default()
    }));
    ai.add(ProviderDef {
        id: "org.devlive.devforge.eval.replay".into(),
        plugin: PluginId::parse("org.devlive.devforge.eval")?,
        title: "replay".into(),
        implementation: "provider".into(),
        models: vec![ModelInfo {
            id: "replay".into(),
            title: None,
            context: 200_000,
            max_output: 32_000,
            capabilities: vec![],
            efforts: vec![],
        }],
        dynamic_models: false,
        hosts: vec![],
    });
    settings.set(
        ROLES,
        json!({ "agent": { "provider": "org.devlive.devforge.eval.replay", "model": "replay" } }),
    )?;
    let agents = Arc::new(Agents::new(
        store,
        ai,
        egress,
        Arc::new(AiContext::default()),
        Arc::new(ApprovalPolicies::default()),
        Arc::default(),
    )?);
    agents.set_files(
        |path| std::fs::read_to_string(path).ok(),
        |undo| undo.undo(&mut Disk),
    );
    let mut tools = crate::ai_ide_tools::tools(&Arc::new(Ide {
        symbols: Box::new(|_, _, _| Vec::new()),
        problems: Box::new(|_| None),
        open_files: Box::new(Vec::new),
        apply: Box::new(|set| devforge_refactor::apply(&set, &mut Disk)),
    }));
    tools.retain(|tool| tool.spec().risk != Risk::Execute);
    if !commands.is_empty() {
        settings.set(crate::ai_egress::SANDBOX, json!(sandbox))?;
        tools.push(Arc::new(Listed {
            terminal: crate::ai_ide_tools::TerminalCommand(None),
            commands: commands.to_vec(),
        }));
    }
    agents.add_tools(tools);
    agents.add_tool(Arc::new(crate::ai_subagents::Investigate));
    agents.add_tool(Arc::new(crate::ai_skills::UseSkill(Arc::clone(
        agents.egress(),
    ))));
    Ok((agents, settings))
}

fn name_of(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn read(dir: &Path, file: &str) -> Result<String> {
    std::fs::read_to_string(dir.join(file)).map_err(|e| {
        Error::new("eval.io").with("reason", format!("{}: {e}", dir.join(file).display()))
    })
}

/// Runs case `dir` on its recording, in the empty folder `work`.
pub fn run_case(dir: &Path, work: &Path) -> Result<Outcome> {
    let recording: Recording = serde_json::from_str(&read(dir, "replay.json")?)
        .map_err(|e| Error::new("eval.case-invalid").with("reason", e.to_string()))?;
    let tokens = recording
        .turns
        .iter()
        .fold((0, 0), |(i, o), t| (i + t.usage.input, o + t.usage.output));
    let replay = Arc::new(Replay::new(recording));
    let ran = carry_out(
        dir,
        work,
        Arc::clone(&replay) as Arc<dyn Backend>,
        // What a recording runs is known.
        Sandbox::Off,
        CASE_TIMEOUT,
    )?;
    let mut failures = ran.late;
    if let Some(trouble) = replay.trouble.lock().expect("trouble").take() {
        failures.push(trouble);
    }
    let turns = replay.next.load(Ordering::SeqCst);
    let recorded = replay.turns.len();
    failures.extend(unused(&ran.calls, &replay.turns));
    failures.extend(wasted(ran.rereads, &replay.turns));
    if failures.is_empty() && turns < recorded && !ran.skipped {
        failures.push(format!(
            "the run ended after {turns} of {recorded} recorded turns"
        ));
    }
    failures.extend(ran.wrong);
    Ok(Outcome {
        case: name_of(dir),
        passed: failures.is_empty() && !ran.skipped,
        skipped: ran.skipped,
        finish: ran.finish,
        turns,
        input_tokens: tokens.0,
        output_tokens: tokens.1,
        failures,
    })
}

/// Runs case `dir` with the model of `route`, in the empty folder `work`, taking its tokens off
/// `left`. Also gives what the model did, as a recording.
pub fn run_live(
    dir: &Path,
    work: &Path,
    ai: &Arc<Ai>,
    route: &Route,
    left: &Arc<AtomicU64>,
) -> Result<(Outcome, Recording)> {
    let live = Arc::new(Live {
        ai: Arc::clone(ai),
        route: route.clone(),
        turns: Mutex::default(),
        left: Arc::clone(left),
        trouble: Mutex::default(),
    });
    let ran = carry_out(
        dir,
        work,
        Arc::clone(&live) as Arc<dyn Backend>,
        Sandbox::Offline,
        LIVE_TIMEOUT,
    )?;
    let mut failures = ran.late;
    failures.extend(live.trouble.lock().expect("trouble").take());
    failures.extend(ran.wrong);
    let turns = std::mem::take(&mut *live.turns.lock().expect("turns"));
    failures.extend(unused(&ran.calls, &turns));
    failures.extend(wasted(ran.rereads, &turns));
    let sum = |of: fn(&Usage) -> u64| turns.iter().map(|turn| of(&turn.usage)).sum();
    let outcome = Outcome {
        case: name_of(dir),
        passed: failures.is_empty() && !ran.skipped,
        skipped: ran.skipped,
        finish: ran.finish,
        turns: turns.len(),
        input_tokens: sum(|u| u.input + u.cache_read + u.cache_write),
        output_tokens: sum(|u| u.output),
        failures,
    };
    Ok((outcome, Recording { turns }))
}

/// How the run of a case ended.
#[derive(Default)]
struct Ran {
    /// It cannot be run here.
    skipped: bool,
    finish: String,
    /// Said when it took too long.
    late: Vec<String>,
    /// What the project is not as it should be.
    wrong: Vec<String>,
    /// The tools the run had to use.
    calls: Vec<String>,
    rereads: Option<usize>,
}

/// Whether `request` is one of an agent the run asked: only those cannot ask others.
fn is_sub(request: &Request) -> bool {
    let name = crate::ai_subagents::TOOL;
    !request.tools.is_empty() && request.tools.iter().all(|tool| tool.name != name)
}

/// The files the run read itself though agents it asked had read them before.
pub fn reread(turns: &[Turn]) -> Vec<String> {
    let mut theirs = std::collections::BTreeSet::new();
    let mut again = std::collections::BTreeSet::new();
    for turn in turns {
        let reads = turn.calls.iter().filter(|call| call.name == "read_file");
        for path in reads.filter_map(|call| call.input["path"].as_str()) {
            let path = path.trim_start_matches("./").to_string();
            if turn.sub {
                theirs.insert(path);
            } else if theirs.contains(&path) {
                again.insert(path);
            }
        }
    }
    again.into_iter().collect()
}

fn wasted(most: Option<usize>, turns: &[Turn]) -> Option<String> {
    let again = reread(turns);
    most.filter(|most| again.len() > *most).map(|most| {
        let (count, files) = (again.len(), again.join(", "));
        format!("it read {count} files again, at most {most} are fine: {files}")
    })
}

/// Tells which of `calls` are in none of `turns`.
fn unused(calls: &[String], turns: &[Turn]) -> Vec<String> {
    let used = |name: &String| {
        turns
            .iter()
            .flat_map(|turn| &turn.calls)
            .any(|call| call.name == *name)
    };
    calls
        .iter()
        .filter(|name| !used(name))
        .map(|name| format!("it never used {name}"))
        .collect()
}

fn carry_out(
    dir: &Path,
    work: &Path,
    backend: Arc<dyn Backend>,
    sandbox: Sandbox,
    limit: Duration,
) -> Result<Ran> {
    let case: Case = toml::from_str(&read(dir, "case.toml")?)
        .map_err(|e| Error::new("eval.case-invalid").with("reason", e.to_string()))?;
    let root: PathBuf = work.canonicalize().map_err(|e| io(&e))?;
    let runs = !case.commands.is_empty() || !case.run.is_empty();
    if !case.needs.iter().all(|program| has(program))
        || (runs && crate::ai_sandbox::command(&root, "true", &sandbox.into()).is_err())
    {
        return Ok(Ran {
            skipped: true,
            finish: "skipped".into(),
            ..Ran::default()
        });
    }
    let (agents, _settings) = agents(backend, &case.commands, sandbox)?;
    if dir.join("project").is_dir() {
        copy_dir(&dir.join("project"), &root).map_err(|e| io(&e))?;
    }
    let started = agents.start(Task {
        session: None,
        workspace: root.clone(),
        text: case.task.clone(),
        mode: case.mode,
        mentions: vec![],
        items: vec![],
        route: None,
        instead: None,
        images: Vec::new(),
        apart: false,
        goal: None,
    })?;
    let id = started["session"]
        .as_i64()
        .ok_or_else(|| Error::new("eval.case-invalid").with("reason", "no session"))?;
    let until = Instant::now() + limit;
    let mut late = Vec::new();
    let finish = loop {
        let open = agents.open(id)?;
        for call in open["waiting"].as_array().into_iter().flatten() {
            if let Some(call) = call.as_str() {
                let _ = agents.approve(id, call, Answer::Approve, false);
            }
        }
        if open["running"] == false {
            let session = agents.list(None)?.into_iter().find(|s| s.id == id);
            break session.and_then(|s| s.finish).unwrap_or_default();
        }
        if Instant::now() > until {
            agents.cancel(id);
            late.push("the run took too long".to_string());
            break "timeout".to_string();
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let mut wrong = check(&root, &case.expect);
    // A run that was given up may still be writing.
    if late.is_empty() {
        wrong.extend(try_out(dir, &root, &case, sandbox)?);
    }
    Ok(Ran {
        skipped: false,
        finish,
        late,
        wrong,
        calls: case.calls,
        rereads: case.rereads,
    })
}

/// The cases under `root`, by name.
pub fn cases(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.join("case.toml").is_file())
        .collect();
    found.sort();
    found
}

#[cfg(test)]
#[path = "ai_eval_test.rs"]
mod tests;
