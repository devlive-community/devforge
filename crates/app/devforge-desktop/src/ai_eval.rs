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
//! A recording (`replay.json`) answers the agent's requests in order, one turn each:
//! `{"turns": [{"sees": "…", "text": "…", "calls": [{"name": "…", "input": {…}}],
//! "usage": {"input": 0, "output": 0}}]}`. `sees` is text the request must hold (a tool's
//! answer, say): when the agent's run went elsewhere the recording no longer fits, and the case
//! fails rather than replaying nonsense. A run that asks for more turns than recorded fails too.
//!
//! The calls the agent asks the user about are approved: the case measures what the agent does,
//! not the user.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_ai::{
    AgentMode, Ai, Answer, Backend, Block, Delta, ModelInfo, ProviderDef, Request, StopReason,
    Usage,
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
use crate::settings::SettingsService;

/// How long a case may run.
const CASE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub task: String,
    #[serde(default)]
    pub mode: Option<AgentMode>,
    #[serde(default)]
    pub expect: Vec<Expect>,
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

fn agents(backend: Arc<dyn Backend>) -> Result<(Arc<Agents>, Arc<SettingsService>)> {
    let platform = PluginId::parse(crate::i18n::PLATFORM)?;
    let settings = Arc::new(SettingsService::new(&platform, None)?);
    let store = Arc::new(Store::in_memory()?);
    let egress = Arc::new(Egress::new(Arc::clone(&settings), Arc::clone(&store))?);
    let ai = Arc::new(Ai::new(backend));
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
    agents.add_tools(crate::ai_ide_tools::tools(&Arc::new(Ide {
        symbols: Box::new(|_, _, _| Vec::new()),
        problems: Box::new(|_| None),
        open_files: Box::new(Vec::new),
        apply: Box::new(|set| devforge_refactor::apply(&set, &mut Disk)),
    })));
    Ok((agents, settings))
}

/// Runs case `dir` with the model `backend`, which has `replay` say what went wrong.
pub fn run_case(dir: &Path) -> Result<Outcome> {
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let read = |file: &str| {
        std::fs::read_to_string(dir.join(file)).map_err(|e| {
            Error::new("eval.io").with("reason", format!("{}: {e}", dir.join(file).display()))
        })
    };
    let case: Case = toml::from_str(&read("case.toml")?)
        .map_err(|e| Error::new("eval.case-invalid").with("reason", e.to_string()))?;
    let recording: Recording = serde_json::from_str(&read("replay.json")?)
        .map_err(|e| Error::new("eval.case-invalid").with("reason", e.to_string()))?;
    let tokens = recording
        .turns
        .iter()
        .fold((0, 0), |(i, o), t| (i + t.usage.input, o + t.usage.output));
    let replay = Arc::new(Replay::new(recording));
    let (agents, _settings) = agents(Arc::clone(&replay) as Arc<dyn Backend>)?;
    let project = tempfile::tempdir().map_err(|e| io(&e))?;
    let root: PathBuf = project.path().canonicalize().map_err(|e| io(&e))?;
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
        images: Vec::new(),
        unattended: false,
    })?;
    let id = started["session"]
        .as_i64()
        .ok_or_else(|| Error::new("eval.case-invalid").with("reason", "no session"))?;
    let until = Instant::now() + CASE_TIMEOUT;
    let mut failures = Vec::new();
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
            failures.push("the run took too long".to_string());
            break "timeout".to_string();
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    if let Some(trouble) = replay.trouble.lock().expect("trouble").take() {
        failures.push(trouble);
    }
    let turns = replay.next.load(Ordering::SeqCst);
    let recorded = replay.turns.len();
    if failures.is_empty() && turns < recorded {
        failures.push(format!(
            "the run ended after {turns} of {recorded} recorded turns"
        ));
    }
    failures.extend(check(&root, &case.expect));
    Ok(Outcome {
        case: name,
        passed: failures.is_empty(),
        finish,
        turns,
        input_tokens: tokens.0,
        output_tokens: tokens.1,
        failures,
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
