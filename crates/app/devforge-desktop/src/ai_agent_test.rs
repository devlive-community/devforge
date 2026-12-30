use std::sync::{Arc, Mutex};
use std::time::Duration;

use devforge_ai::{
    AgentMode, Ai, Answer, Backend, Block, Delta, ModelInfo, ProviderDef, Request, Risk,
    StopReason, ToolDef, ToolSpec,
};
use devforge_base::{CancellationToken, PluginId, Result};
use devforge_store::Store;
use serde_json::{Value, json};

use super::{Agents, ApprovalPolicies, ApprovalPolicyDef, Task};
use crate::ai_context::AiContext;
use crate::ai_egress::{Egress, ROLES};
use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx};
use crate::settings::SettingsService;

/// Calls the tool the task names (`call <tool> <path>`) once, then says it is done.
#[derive(Default)]
struct Caller(Mutex<Vec<Request>>);

impl Backend for Caller {
    fn stream(
        &self,
        _provider: &ProviderDef,
        _model: &str,
        request: &Request,
        _token: &CancellationToken,
        sink: &mut dyn FnMut(Delta),
    ) -> Result<()> {
        self.0.lock().expect("seen").push(request.clone());
        sink(Delta::Start { model: "m".into() });
        // A long conversation tells none: its length is then estimated, as it really is.
        let said: usize = request.messages.iter().map(|m| m.text().len()).sum();
        if said < 10_000 {
            sink(Delta::Usage {
                usage: devforge_ai::Usage {
                    input: 10,
                    output: 1,
                    ..Default::default()
                },
            });
        }
        let last = request.messages.last().expect("message");
        if last.text().contains("Write only the summary") {
            sink(Delta::Text {
                index: 0,
                text: "what happened".into(),
            });
            sink(Delta::BlockEnd { index: 0 });
            sink(Delta::Stop {
                reason: StopReason::EndTurn,
            });
            return Ok(());
        }
        let has_text = last.content.iter().any(|b| matches!(b, Block::Text { .. }));
        let answered = last.content.iter().find_map(|block| match block {
            Block::ToolResult { content, .. } => Some(content.clone()),
            _ => None,
        });
        if let Some(result) = answered.filter(|_| !has_text) {
            sink(Delta::Text {
                index: 0,
                text: format!("done: {}", result.lines().next().unwrap_or_default()),
            });
            sink(Delta::BlockEnd { index: 0 });
            sink(Delta::Stop {
                reason: StopReason::EndTurn,
            });
            return Ok(());
        }
        let task = last.text();
        let asked = task.split_once("call ").map_or("", |(_, rest)| rest.trim());
        let (tool, rest) = asked.split_once(' ').unwrap_or((asked, "a.txt"));
        let tool = if tool.is_empty() { "read_file" } else { tool };
        let input: Value = if rest.trim_start().starts_with('{') {
            serde_json::from_str(rest).expect("input")
        } else {
            json!({ "path": rest.trim() })
        };
        sink(Delta::ToolUseStart {
            index: 0,
            id: "c1".into(),
            name: tool.into(),
        });
        sink(Delta::ToolInput {
            index: 0,
            json: input.to_string(),
        });
        sink(Delta::BlockEnd { index: 0 });
        sink(Delta::Stop {
            reason: StopReason::ToolUse,
        });
        Ok(())
    }
}

/// An edit tool that only records what it was asked to touch.
#[derive(Default)]
struct Touch(Mutex<Vec<String>>);

impl AgentTool for Touch {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            def: ToolDef {
                name: "touch".into(),
                description: "touch".into(),
                input_schema: json!({ "type": "object", "required": ["path"] }),
            },
            risk: Risk::Edit,
        }
    }

    fn run(&self, _cx: &ToolCx<'_>, input: &Value) -> Result<ToolAnswer> {
        self.0
            .lock()
            .expect("touched")
            .push(input["path"].as_str().unwrap_or_default().into());
        Ok(ToolAnswer {
            text: "touched".into(),
            files: vec![],
            undo: None,
            ..ToolAnswer::default()
        })
    }
}

struct Fixture {
    agents: Arc<Agents>,
    settings: Arc<SettingsService>,
    policies: Arc<ApprovalPolicies>,
    touch: Arc<Touch>,
    backend: Arc<Caller>,
    project: tempfile::TempDir,
}

fn setup() -> Fixture {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let store = Arc::new(Store::in_memory().expect("store"));
    let egress = Arc::new(Egress::new(Arc::clone(&settings), Arc::clone(&store)).expect("egress"));
    let backend = Arc::new(Caller::default());
    let ai = Arc::new(Ai::new(Arc::clone(&backend) as Arc<dyn Backend>));
    ai.add(ProviderDef {
        id: "com.example.ai.p".into(),
        plugin: PluginId::parse("com.example.ai").expect("id"),
        title: "p".into(),
        implementation: "provider".into(),
        models: vec![ModelInfo {
            id: "m".into(),
            title: None,
            context: 200_000,
            max_output: 64_000,
            capabilities: vec![devforge_ai::Capability::Images],
            efforts: vec![],
        }],
        dynamic_models: false,
        hosts: vec![],
    });
    let policies = Arc::new(ApprovalPolicies::default());
    let agents = Arc::new(
        Agents::new(
            store,
            ai,
            egress,
            Arc::new(AiContext::default()),
            Arc::clone(&policies),
            Arc::default(),
        )
        .expect("agents"),
    );
    let touch = Arc::new(Touch::default());
    agents.add_tool(Arc::clone(&touch) as Arc<dyn AgentTool>);
    let project = tempfile::tempdir().expect("project");
    std::fs::write(project.path().join("a.txt"), "alpha\n").expect("a");
    Fixture {
        agents,
        settings,
        policies,
        touch,
        backend,
        project,
    }
}

fn configured() -> Fixture {
    let fixture = setup();
    fixture
        .settings
        .set(
            ROLES,
            json!({ "agent": { "provider": "com.example.ai.p", "model": "m" } }),
        )
        .expect("set");
    fixture
}

fn task(fixture: &Fixture, text: &str, mode: Option<AgentMode>) -> Task {
    Task {
        session: None,
        workspace: fixture.project.path().to_path_buf(),
        text: text.into(),
        mode,
        mentions: vec![],
        items: vec![],
        route: None,
        instead: None,
        images: Vec::new(),
        apart: false,
        goal: None,
    }
}

fn session_of(started: &Value) -> i64 {
    started["session"].as_i64().expect("session")
}

fn wait(mut done: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out");
}

fn finished(fixture: &Fixture, id: i64) -> String {
    let mut finish = None;
    wait(|| {
        let session = fixture
            .agents
            .list(None)
            .expect("list")
            .into_iter()
            .find(|s| s.id == id);
        finish = session.filter(|s| !s.running).and_then(|s| s.finish);
        finish.is_some()
    });
    finish.expect("finish")
}

#[test]
fn modes_stay_within_the_policy_and_need_someone_to_decide() {
    let fixture = setup();
    let available = |fixture: &Fixture| {
        fixture
            .agents
            .modes(None)
            .expect("modes")
            .into_iter()
            .map(|m| (m.mode, m.available, m.policy.is_some()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        available(&fixture),
        [
            (AgentMode::Ask, true, false),
            (AgentMode::Plan, true, false),
            (AgentMode::Edit, true, false),
            (AgentMode::Auto, false, false),
        ]
    );
    fixture.policies.add(ApprovalPolicyDef {
        id: "com.example.auto.auto".into(),
        plugin: PluginId::parse("com.example.auto").expect("id"),
        mode: AgentMode::Auto,
        title: "auto".into(),
        implementation: "policy".into(),
    });
    // Contributed, but past what the policy allows (edit by default).
    assert_eq!(available(&fixture)[3], (AgentMode::Auto, false, true));
    fixture
        .settings
        .set(crate::ai_egress::AGENT_MODE, json!("ask"))
        .expect("mode");
    assert_eq!(available(&fixture)[2], (AgentMode::Edit, false, false));
}

#[test]
fn tasks_are_checked_before_they_start() {
    let fixture = setup();
    let code = |task: Task| {
        fixture
            .agents
            .start(task)
            .expect_err("refused")
            .code()
            .to_string()
    };
    assert_eq!(code(task(&fixture, "go", None)), "ai.not-configured");
    assert_eq!(code(task(&fixture, " ", None)), "ai.question-empty");
    let mut nowhere = task(&fixture, "go", None);
    nowhere.workspace = fixture.project.path().join("missing");
    assert_eq!(code(nowhere), "ai.workspace-required");
    let fixture = configured();
    let code = |task: Task| {
        fixture
            .agents
            .start(task)
            .expect_err("refused")
            .code()
            .to_string()
    };
    assert_eq!(
        code(task(&fixture, "go", Some(AgentMode::Auto))),
        "ai.mode-not-allowed"
    );
}

#[test]
fn read_tools_run_and_the_session_keeps_the_run() {
    let fixture = configured();
    let started = fixture
        .agents
        .start(task(&fixture, "please call read_file a.txt", None))
        .expect("start");
    let id = session_of(&started);
    assert_eq!(started["mode"], "edit");
    assert_eq!(finished(&fixture, id), "done");
    let opened = fixture.agents.open(id).expect("open");
    let messages = opened["messages"].as_array().expect("messages");
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[3]["content"][0]["text"], "done:     1| alpha");
    let steps = opened["steps"].as_array().expect("steps");
    let kinds: Vec<&str> = steps.iter().filter_map(|s| s["kind"].as_str()).collect();
    assert_eq!(
        kinds,
        ["started", "request", "call", "result", "request", "ended"]
    );
    assert_eq!(steps[2]["decision"], "allow");
    // What a trace of the task is made of.
    assert!(steps.iter().all(|step| step["at"].as_i64().is_some()));
    assert_eq!(steps[1]["usage"]["input"], 10);
    assert!(steps[1]["ms"].is_u64() && steps[0]["compactAt"].is_u64());
    // The first request offered every tool of the mode.
    let seen = fixture.backend.0.lock().expect("seen");
    let mut names: Vec<&str> = seen[0].tools.iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["list_dir", "read_file", "touch"]);
}

#[test]
fn a_long_session_is_summarized_and_still_shown_whole() {
    let fixture = configured();
    // More than three quarters of the model's 200,000 tokens.
    let long = format!("{} call read_file a.txt", "word ".repeat(130_000));
    let id = session_of(
        &fixture
            .agents
            .start(task(&fixture, &long, None))
            .expect("start"),
    );
    assert_eq!(finished(&fixture, id), "done");
    let mut next = task(&fixture, "call read_file a.txt", None);
    next.session = Some(id);
    fixture.agents.start(next).expect("go on");
    assert_eq!(finished(&fixture, id), "done");
    let sent = fixture.backend.0.lock().expect("seen").clone();
    let first = sent
        .iter()
        .find(|r| {
            r.messages[0]
                .text()
                .starts_with(devforge_ai::compact::SUMMARY_START)
        })
        .expect("a request from the summary");
    assert_eq!(first.messages.len(), 1);
    let opened = fixture.agents.open(id).expect("open");
    let messages = opened["messages"].as_array().expect("messages");
    assert_eq!(messages[0]["content"][0]["text"], long.trim());
    assert!(
        messages.iter().any(|m| m["content"][0]["text"]
            .as_str()
            .is_some_and(|t| t.starts_with(devforge_ai::compact::SUMMARY_START))),
        "the summary is where it took over"
    );
    let steps = opened["steps"].as_array().expect("steps");
    assert!(
        steps
            .iter()
            .any(|s| s["kind"] == "compacted" && s["ok"] == true)
    );
}

#[test]
fn changes_wait_for_the_user() {
    let fixture = configured();
    let id = session_of(
        &fixture
            .agents
            .start(task(&fixture, "call touch b.txt", None))
            .expect("start"),
    );
    wait(|| {
        !fixture.agents.open(id).expect("open")["waiting"]
            .as_array()
            .expect("w")
            .is_empty()
    });
    assert!(fixture.touch.0.lock().expect("touched").is_empty());
    assert_eq!(
        fixture
            .agents
            .approve(id, "nope", Answer::Approve, false)
            .expect_err("unknown")
            .code(),
        "ai.call-unknown"
    );
    fixture
        .agents
        .approve(id, "c1", Answer::Approve, true)
        .expect("approve");
    assert_eq!(finished(&fixture, id), "done");
    assert_eq!(*fixture.touch.0.lock().expect("touched"), ["b.txt"]);

    // Declined, the model hears why; in plan mode it is not even offered.
    let id = session_of(
        &fixture
            .agents
            .start(task(&fixture, "call touch c.txt", None))
            .expect("start"),
    );
    wait(|| {
        !fixture.agents.open(id).expect("open")["waiting"]
            .as_array()
            .expect("w")
            .is_empty()
    });
    fixture
        .agents
        .approve(
            id,
            "c1",
            Answer::Deny {
                reason: Some("no".into()),
            },
            false,
        )
        .expect("deny");
    assert_eq!(finished(&fixture, id), "done");
    let opened = fixture.agents.open(id).expect("open");
    assert_eq!(
        opened["messages"][3]["content"][0]["text"],
        "done: The user declined this call: no"
    );
    let id = session_of(
        &fixture
            .agents
            .start(task(&fixture, "call touch d.txt", Some(AgentMode::Plan)))
            .expect("start"),
    );
    assert_eq!(finished(&fixture, id), "done");
    let opened = fixture.agents.open(id).expect("open");
    assert_eq!(
        opened["messages"][3]["content"][0]["text"],
        "done: There is no tool named \"touch\"."
    );
    assert_eq!(fixture.touch.0.lock().expect("touched").len(), 1);
}

#[test]
fn stopping_a_waiting_run_keeps_what_it_did() {
    let fixture = configured();
    let id = session_of(
        &fixture
            .agents
            .start(task(&fixture, "call touch b.txt", None))
            .expect("start"),
    );
    wait(|| {
        !fixture.agents.open(id).expect("open")["waiting"]
            .as_array()
            .expect("w")
            .is_empty()
    });
    assert_eq!(
        fixture.agents.delete(id).expect_err("running").code(),
        "ai.answer-running"
    );
    fixture.agents.cancel(id);
    assert_eq!(finished(&fixture, id), "stopped");
    let opened = fixture.agents.open(id).expect("open");
    assert_eq!(opened["messages"].as_array().expect("m").len(), 3);
    // The session goes on with the next task.
    fixture
        .agents
        .start(Task {
            session: Some(id),
            ..task(&fixture, "call read_file a.txt", None)
        })
        .expect("again");
    wait(|| {
        fixture.agents.open(id).expect("open")["messages"]
            .as_array()
            .expect("m")
            .len()
            == 6
    });
    fixture.agents.delete(id).ok();
}

/// Change sets on disk, as the IDE applies them.
struct Disk;

fn io(e: std::io::Error) -> devforge_base::Error {
    devforge_base::Error::new("test.io").with("reason", e.to_string())
}

impl devforge_refactor::Files for Disk {
    fn read(&self, path: &std::path::Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn write(&mut self, path: &std::path::Path, text: &str) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        std::fs::write(path, text).map_err(io)
    }

    fn rename(&mut self, from: &std::path::Path, to: &std::path::Path) -> Result<()> {
        std::fs::rename(from, to).map_err(io)
    }

    fn delete(&mut self, path: &std::path::Path) -> Result<()> {
        std::fs::remove_file(path).map_err(io)
    }
}

fn approve_next(fixture: &Fixture, id: i64) {
    let mut call = String::new();
    wait(|| {
        let opened = fixture.agents.open(id).expect("open");
        match opened["waiting"]
            .as_array()
            .and_then(|w| w.first())
            .and_then(Value::as_str)
        {
            Some(waiting) => {
                call = waiting.to_string();
                true
            }
            None => false,
        }
    });
    fixture
        .agents
        .approve(id, &call, Answer::Approve, false)
        .expect("approve");
}

#[test]
fn checkpoints_are_reviewed_and_rolled_back() {
    let fixture = configured();
    let ide = Arc::new(crate::ai_ide_tools::Ide {
        symbols: Box::new(|_: &std::path::Path, _: &str, _: usize| Vec::new()),
        problems: Box::new(|_: &std::path::Path| None),
        open_files: Box::new(Vec::new),
        apply: Box::new(|set: devforge_refactor::ChangeSet| {
            devforge_refactor::apply(&set, &mut Disk)
        }),
    });
    fixture.agents.add_tools(crate::ai_ide_tools::tools(&ide));
    fixture.agents.set_files(
        |path| std::fs::read_to_string(path).ok(),
        |undo| undo.undo(&mut Disk),
    );
    let root = fixture.project.path();
    let made = r#"call create_file {"path":"n.txt","text":"one\n"}"#;
    let id = session_of(
        &fixture
            .agents
            .start(task(&fixture, made, None))
            .expect("start"),
    );
    approve_next(&fixture, id);
    assert_eq!(finished(&fixture, id), "done");
    let edit = r#"call edit_file {"path":"a.txt","oldText":"alpha","newText":"beta"}"#;
    fixture
        .agents
        .start(Task {
            session: Some(id),
            ..task(&fixture, edit, None)
        })
        .expect("again");
    approve_next(&fixture, id);
    assert_eq!(finished(&fixture, id), "done");

    let checkpoints = fixture.agents.checkpoints(id).expect("checkpoints");
    let summary: Vec<(&str, Vec<String>)> = checkpoints
        .iter()
        .map(|c| (c.tool.as_str(), c.files.clone()))
        .collect();
    assert_eq!(
        summary,
        [
            ("create_file", vec!["n.txt".to_string()]),
            ("edit_file", vec!["a.txt".to_string()])
        ]
    );
    let review = fixture.agents.review(id).expect("review");
    let shown: Vec<(&str, &str, Option<&str>, Option<&str>)> = review
        .iter()
        .map(|f| {
            (
                f.path.as_str(),
                f.status,
                f.before.as_deref(),
                f.after.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("n.txt", "added", None, Some("one\n")),
            ("a.txt", "modified", Some("alpha\n"), Some("beta\n")),
        ]
    );

    // Changed by hand since: nothing is taken back.
    std::fs::write(root.join("a.txt"), "mine\n").expect("hand");
    let (first, second) = (checkpoints[0].id, checkpoints[1].id);
    let stale = fixture.agents.rollback(id, first).expect_err("stale");
    assert_eq!(stale.code(), "ai.rollback-stale");
    assert!(root.join("n.txt").exists());
    std::fs::write(root.join("a.txt"), "beta\n").expect("back");

    fixture.agents.rollback(id, second).expect("rollback");
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).expect("a"),
        "alpha\n"
    );
    assert_eq!(fixture.agents.review(id).expect("review").len(), 1);
    assert_eq!(
        fixture
            .agents
            .rollback(id, second)
            .expect_err("gone")
            .code(),
        "ai.checkpoint-unknown"
    );
    let opened = fixture.agents.open(id).expect("open");
    let last = opened["messages"]
        .as_array()
        .expect("m")
        .last()
        .expect("last")
        .to_string();
    assert!(
        last.contains("took back") && last.contains("edit_file (a.txt)"),
        "{last}"
    );

    fixture.agents.rollback(id, first).expect("all");
    assert!(!root.join("n.txt").exists());
    assert!(fixture.agents.review(id).expect("review").is_empty());
}

#[test]
fn an_earlier_message_is_replaced_with_all_that_came_after_it() {
    let fixture = configured();
    let ide = Arc::new(crate::ai_ide_tools::Ide {
        symbols: Box::new(|_: &std::path::Path, _: &str, _: usize| Vec::new()),
        problems: Box::new(|_: &std::path::Path| None),
        open_files: Box::new(Vec::new),
        apply: Box::new(|set: devforge_refactor::ChangeSet| {
            devforge_refactor::apply(&set, &mut Disk)
        }),
    });
    fixture.agents.add_tools(crate::ai_ide_tools::tools(&ide));
    fixture.agents.set_files(
        |path| std::fs::read_to_string(path).ok(),
        |undo| undo.undo(&mut Disk),
    );
    let root = fixture.project.path();
    let content = || std::fs::read_to_string(root.join("a.txt")).expect("a");
    let run = |session: Option<i64>, text: &str, instead: Option<super::Instead>, edits: bool| {
        let id = session_of(
            &fixture
                .agents
                .start(Task {
                    session,
                    instead,
                    ..task(&fixture, text, None)
                })
                .expect("start"),
        );
        if edits {
            approve_next(&fixture, id);
        }
        assert_eq!(finished(&fixture, id), "done");
        id
    };
    let edit = |from: &str, to: &str| {
        format!(r#"call edit_file {{"path":"a.txt","oldText":"{from}","newText":"{to}"}}"#)
    };
    // Every call of this model has the same id: only the last one's change is taken back.
    let id = run(None, &edit("alpha", "beta"), None, true);
    run(Some(id), &edit("beta", "gamma"), None, true);
    assert_eq!(content(), "gamma\n");
    let second = super::Instead {
        message: 4,
        undo: true,
    };
    run(Some(id), "call read_file a.txt", Some(second), false);
    assert_eq!(content(), "beta\n");
    let opened = fixture.agents.open(id).expect("open");
    let messages = opened["messages"].as_array().expect("messages");
    assert_eq!(messages.len(), 8);
    assert!(messages[4].to_string().contains("call read_file"));
    assert!(!opened["messages"].to_string().contains("gamma"));
    let calls: Vec<&str> = opened["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .filter_map(|step| step["call"]["name"].as_str())
        .collect();
    assert_eq!(calls, ["edit_file", "read_file"]);

    // Results are no message to change, nor is an answer.
    for message in [1, 2, 99] {
        let wrong = fixture.agents.start(Task {
            session: Some(id),
            instead: Some(super::Instead {
                message,
                undo: false,
            }),
            ..task(&fixture, "again", None)
        });
        assert_eq!(wrong.expect_err("wrong").code(), "ai.message-unknown");
    }

    // Another session goes on from an answer; this one stays.
    let steps = |id: i64| fixture.agents.open(id).expect("open")["steps"].to_string();
    let before = steps(id);
    let other = fixture.agents.fork(id, 2).expect("fork");
    let forked = fixture.agents.open(other).expect("open");
    assert_eq!(forked["messages"].as_array().expect("messages").len(), 3);
    assert_eq!(forked["taken"], 3);
    assert!(steps(other).contains("edit_file") && !steps(other).contains("read_file"));
    assert_eq!(steps(id), before);
    let last = fixture.agents.fork(other, 2).expect("fork");
    let titles: Vec<String> = fixture
        .agents
        .list(None)
        .expect("list")
        .iter()
        .map(|s| s.title.clone())
        .collect();
    let titled = |end: &str| titles.iter().filter(|title| title.ends_with(end)).count();
    assert_eq!(
        (titled(" (2)"), titled(" (3)"), titled(" (2) (2)")),
        (1, 1, 0)
    );
    assert!(
        fixture
            .agents
            .checkpoints(other)
            .expect("checkpoints")
            .is_empty()
    );
    run(Some(other), "call read_file a.txt", None, false);
    assert_eq!(steps(id), before);
    for message in [0, 1, 99] {
        let wrong = fixture.agents.fork(id, message).expect_err("wrong");
        assert_eq!(wrong.code(), "ai.message-unknown");
    }
    for made in [other, last] {
        fixture.agents.delete(made).expect("delete");
    }

    // The first one, and the files stay as they are.
    let first = super::Instead {
        message: 0,
        undo: false,
    };
    run(Some(id), "call read_file a.txt", Some(first), false);
    assert_eq!(content(), "beta\n");
    let opened = fixture.agents.open(id).expect("open");
    assert_eq!(opened["messages"].as_array().expect("messages").len(), 4);
    let session = fixture.agents.list(None).expect("list").swap_remove(0);
    assert_eq!(session.title, "call read_file a.txt");
}

#[test]
fn sessions_are_found_by_what_was_said_in_them() {
    let fixture = configured();
    let start = |text: &str| {
        let id = session_of(&fixture.agents.start(task(&fixture, text, None)).expect("s"));
        assert_eq!(finished(&fixture, id), "done");
        id
    };
    let long = format!("Look at İstanbul\n{} PEARS and more", "x ".repeat(40));
    let first = start(&long);
    let second = start("Say apples");
    let found = |query: &str| fixture.agents.search(None, query).expect("search");
    let ids = |query: &str| -> Vec<i64> { found(query).iter().map(|hit| hit.session).collect() };
    let hits = found("pears look");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].session, first);
    assert_eq!(hits[0].text, "Look at İstanbul");
    assert!(found("pears")[0].text.starts_with("…x x"));
    assert!(found("pears")[0].text.ends_with("PEARS and more"));
    assert_eq!(ids("APPLES"), [second]);
    assert_eq!(ids(""), [second, first]);
    assert!(ids("plums").is_empty());
}

#[test]
fn outside_agents_get_only_the_read_tools() {
    let fixture = setup();
    let root = fixture.project.path();
    let mut names: Vec<String> = fixture
        .agents
        .external_tools(root)
        .expect("tools")
        .into_iter()
        .map(|spec| spec.def.name)
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["list_dir", "read_file"]);
    let token = CancellationToken::new();
    let answer = fixture
        .agents
        .call_external(root, "read_file", &json!({ "path": "a.txt" }), &token)
        .expect("read");
    assert_eq!(answer.text, "    1| alpha\n");
    assert_eq!(answer.files, ["a.txt"]);
    let refused = |name: &str| {
        fixture
            .agents
            .call_external(root, name, &json!({}), &token)
            .expect_err(name)
            .code()
            .to_string()
    };
    assert_eq!(refused("touch"), "ai.tool-approval-required");
    assert_eq!(refused("nothing"), "ai.tool-unknown");
    assert_eq!(fixture.touch.0.lock().expect("touched").len(), 0);
}

#[test]
fn runs_of_plugins_wait_for_approval_too_and_their_end_is_told() {
    let fixture = configured();
    let ended = Arc::new(Mutex::new(Vec::<Value>::new()));
    let heard = Arc::clone(&ended);
    fixture.agents.set_finished(Arc::new(move |event| {
        heard.lock().expect("ended").push(event.clone())
    }));
    let id = session_of(
        &fixture
            .agents
            .start(Task {
                apart: true,
                goal: None,
                ..task(&fixture, "call touch b.txt", None)
            })
            .expect("start"),
    );
    wait(|| fixture.agents.waiting() == [id]);
    assert!(fixture.touch.0.lock().expect("touched").is_empty());
    let call = super::lock(&fixture.agents.live)[&id]
        .waiting
        .keys()
        .next()
        .cloned()
        .expect("a call");
    fixture
        .agents
        .approve(id, &call, Answer::Approve, false)
        .expect("approve");
    assert_eq!(finished(&fixture, id), "done");
    assert!(fixture.agents.waiting().is_empty());
    assert_eq!(fixture.touch.0.lock().expect("touched").len(), 1);
    wait(|| !ended.lock().expect("ended").is_empty());
    let event = ended.lock().expect("ended")[0].clone();
    assert_eq!(event["session"], id);
    assert_eq!(event["finish"], "done");
    let status = fixture.agents.status(id).expect("status");
    assert_eq!(status["running"], false);
    assert_eq!(status["finish"], "done");
    assert_eq!(
        fixture.agents.status(9999).expect_err("unknown").code(),
        "ai.session-unknown"
    );
}

#[test]
fn changes_wait_to_be_looked_at_and_the_model_hears_what_was_put_back() {
    let fixture = configured();
    let ide = Arc::new(crate::ai_ide_tools::Ide {
        symbols: Box::new(|_: &std::path::Path, _: &str, _: usize| Vec::new()),
        problems: Box::new(|_: &std::path::Path| None),
        open_files: Box::new(Vec::new),
        apply: Box::new(|set: devforge_refactor::ChangeSet| {
            devforge_refactor::apply(&set, &mut Disk)
        }),
    });
    fixture.agents.add_tools(crate::ai_ide_tools::tools(&ide));
    fixture.agents.set_files(
        |path| std::fs::read_to_string(path).ok(),
        |undo| undo.undo(&mut Disk),
    );
    fixture
        .agents
        .set_apply(|set| devforge_refactor::apply(&set, &mut Disk));
    let root = fixture.project.path();
    let run = |session: Option<i64>, call: &str| {
        let id = session_of(
            &fixture
                .agents
                .start(Task {
                    session,
                    ..task(&fixture, call, None)
                })
                .expect("start"),
        );
        approve_next(&fixture, id);
        assert_eq!(finished(&fixture, id), "done");
        id
    };
    let id = run(None, r#"call create_file {"path":"n.txt","text":"one\n"}"#);
    let edit = r#"call edit_file {"path":"a.txt","oldText":"alpha","newText":"beta"}"#;
    run(Some(id), edit);
    let waiting = || -> Vec<(String, &'static str)> {
        fixture
            .agents
            .changed_files(root)
            .expect("changes")
            .into_iter()
            .map(|f| (super::relative_to(root, &f.path), f.status))
            .collect()
    };
    assert_eq!(
        waiting(),
        [("a.txt".into(), "modified"), ("n.txt".into(), "added")]
    );
    fixture.agents.put_back(&root.join("a.txt")).expect("back");
    fixture
        .agents
        .accept_changes(&root.join("n.txt"), None, false)
        .expect("accept");
    assert!(waiting().is_empty());
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).expect("a"),
        "alpha\n"
    );
    run(Some(id), edit);
    let messages = fixture.agents.open(id).expect("open")["messages"].to_string();
    assert_eq!(
        messages
            .matches("took back some or all of your changes")
            .count(),
        1
    );
    assert!(messages.contains("\\n- a.txt"), "{messages}");
}

#[test]
fn a_change_is_answered_with_the_errors_it_leaves() {
    let fixture = configured();
    let ide = Arc::new(crate::ai_ide_tools::Ide {
        symbols: Box::new(|_: &std::path::Path, _: &str, _: usize| Vec::new()),
        problems: Box::new(|_: &std::path::Path| None),
        open_files: Box::new(Vec::new),
        apply: Box::new(|set: devforge_refactor::ChangeSet| {
            devforge_refactor::apply(&set, &mut Disk)
        }),
    });
    fixture.agents.add_tools(crate::ai_ide_tools::tools(&ide));
    let gone = || devforge_base::Error::new("ai.tool-unavailable");
    fixture
        .agents
        .set_code(Arc::new(crate::ai_code_tools::Code {
            format: Box::new(|_, _| Ok(None)),
            ask: Box::new(move |_, _, _, _, _| Err(gone())),
            run: Box::new(move |_, _, _, _| Err(gone())),
            configurations: Box::new(|_| Vec::new()),
            report: Box::new(move |_, _| Err(gone())),
            stop: Box::new(|_, _| Ok(())),
            check: Box::new(|_, file, _, _| {
                let text = std::fs::read_to_string(file).unwrap_or_default();
                Ok(Some(
                    text.lines()
                        .enumerate()
                        .filter(|(_, line)| line.contains("wrong"))
                        .map(|(at, line)| crate::ai_ide_tools::Problem {
                            line: at + 1,
                            severity: "error".into(),
                            message: format!("bad: {line}"),
                            source: None,
                        })
                        .collect(),
                ))
            }),
            apply: Box::new(move |_| Err(gone())),
        }));
    let told = |text: &str| {
        let made = format!(r#"call create_file {{"path":"{text}.txt","text":"{text}\n"}}"#);
        let started = fixture.agents.start(task(&fixture, &made, None));
        let id = session_of(&started.expect("start"));
        approve_next(&fixture, id);
        assert_eq!(finished(&fixture, id), "done");
        fixture.agents.open(id).expect("open")["messages"].to_string()
    };
    assert!(told("wrong").contains("wrong.txt:1: error: bad: wrong"));
    assert!(!told("right").contains("The IDE now finds"));
}

#[test]
fn the_projects_rules_go_along_and_only_a_running_session_takes_more() {
    let fixture = configured();
    let root = fixture.project.path();
    std::fs::write(root.join("AGENTS.md"), "Answer in rhymes.\n").expect("rules");
    std::fs::create_dir(root.join("web")).expect("folder");
    std::fs::write(root.join("web/AGENTS.md"), "Web needs spaces.\n").expect("rules");
    std::fs::write(root.join("web/b.txt"), "beta\n").expect("b");
    let started = fixture
        .agents
        .start(task(&fixture, "please call read_file web/b.txt", None))
        .expect("start");
    let id = session_of(&started);
    finished(&fixture, id);
    let seen = fixture.backend.0.lock().expect("seen").clone();
    assert!(
        seen[0]
            .system
            .iter()
            .any(|part| part.text.contains("Answer in rhymes."))
    );
    let results = seen[1].messages.last().expect("results");
    assert!(results.text().contains("Web needs spaces."));

    let mut more = task(&fixture, "and this", None);
    assert_eq!(
        fixture.agents.say(&more).expect_err("no session").code(),
        "ai.agent-not-running"
    );
    more.session = Some(id);
    assert_eq!(
        fixture.agents.say(&more).expect_err("ended").code(),
        "ai.agent-not-running"
    );
}

#[test]
fn a_session_keeps_the_model_chosen_for_it_and_adds_up_what_it_took() {
    let fixture = configured();
    let chosen = devforge_ai::Route {
        provider: "com.example.ai.p".into(),
        model: "m".into(),
        effort: Some(devforge_ai::Effort::High),
    };
    let listed = |fixture: &Fixture| fixture.agents.list(None).expect("list").swap_remove(0);
    let mut first = task(&fixture, "please call read_file a.txt", None);
    first.route = Some(chosen.clone());
    let id = session_of(&fixture.agents.start(first).expect("start"));
    assert_eq!(finished(&fixture, id), "done");
    let session = listed(&fixture);
    assert_eq!(session.route, Some(chosen));
    assert_eq!(session.usage.last.input, 20);
    assert_eq!(session.usage.total, session.usage.last);

    // Without one it follows the settings again.
    let mut next = task(&fixture, "please call read_file a.txt", None);
    next.session = Some(id);
    fixture.agents.start(next).expect("start");
    wait(|| listed(&fixture).usage.total.input == 40);
    let session = listed(&fixture);
    assert_eq!((session.route, session.usage.last.input), (None, 20));

    let routes = fixture.agents.routes(None).expect("routes");
    assert_eq!(
        routes.default.map(|route| route.model).as_deref(),
        Some("m")
    );
    assert_eq!(routes.providers[0].models[0].id, "m");
}

#[test]
fn questions_are_looked_into_by_agents_that_only_read() {
    let fixture = configured();
    fixture
        .agents
        .add_tool(Arc::new(crate::ai_subagents::Investigate));
    let asked = json!({ "questions": [
        { "title": "One", "question": "please call read_file a.txt" },
        { "title": "Two", "question": "please call touch a.txt" },
    ] });
    let started = fixture
        .agents
        .start(task(
            &fixture,
            &format!("please call investigate {asked}"),
            None,
        ))
        .expect("start");
    let id = session_of(&started);
    assert_eq!(finished(&fixture, id), "done");
    // Nothing was changed, whatever the question asked for.
    assert!(fixture.touch.0.lock().expect("touched").is_empty());
    let opened = fixture.agents.open(id).expect("open");
    let result = opened["messages"][2]["content"][0]["content"]
        .as_str()
        .expect("result");
    assert!(result.contains("## One\ndone:     1| alpha"), "{result}");
    assert!(result.contains("## Two\n"), "{result}");
    assert!(result.contains("(Read for this: a.txt)"), "{result}");
    let steps = opened["steps"].as_array().expect("steps");
    let ended: Vec<&str> = steps
        .iter()
        .filter(|step| step["kind"] == "sub" && step["state"] == "done")
        .filter_map(|step| step["title"].as_str())
        .collect();
    assert_eq!(ended.len(), 2);
    // Two requests of its own, and those of both sub-agents.
    let took = fixture.agents.list(None).expect("list")[0].usage;
    let asked = fixture.backend.0.lock().expect("seen").len() as u64;
    assert_eq!((took.last.input, took.last.output), (asked * 10, asked));
    let seen = fixture.backend.0.lock().expect("seen");
    let theirs = seen
        .iter()
        .find(|request| request.system[0].text.contains("for another agent"))
        .expect("theirs");
    let names: Vec<&str> = theirs.tools.iter().map(|t| t.name.as_str()).collect();
    assert!(!names.contains(&"touch") && !names.contains(&"investigate"));
    drop(seen);
    let outside = fixture
        .agents
        .external_tools(fixture.project.path())
        .expect("tools");
    assert!(outside.iter().all(|spec| spec.def.name != "investigate"));
    let status = fixture.agents.status(id).expect("status");
    assert!(
        status["answer"]
            .as_str()
            .is_some_and(|a| a.starts_with("done:"))
    );
}

#[test]
fn a_command_and_a_picture_go_along_with_a_task() {
    let fixture = configured();
    let commands = fixture.project.path().join(".devforge/commands");
    std::fs::create_dir_all(&commands).expect("folder");
    std::fs::write(commands.join("look.md"), "Look at $ARGUMENTS.\n").expect("command");
    let mut looking = task(&fixture, "/look a.txt", None);
    looking.images = vec![crate::ai_agent::Picture {
        media_type: "image/png".into(),
        data: "AAAA".into(),
    }];
    let id = session_of(&fixture.agents.start(looking.clone()).expect("start"));
    finished(&fixture, id);
    let seen = fixture.backend.0.lock().expect("seen").clone();
    let content = &seen[0].messages[0].content;
    assert!(matches!(&content[0], Block::Text { text } if text.contains("Look at a.txt.")));
    assert!(matches!(&content[1], Block::Image { data, .. } if data == "AAAA"));
    assert_eq!(content[2], Block::text("/look a.txt"));
    let commands = fixture.agents.commands(fixture.project.path());
    assert!(commands.iter().any(|command| command.name == "look"));
    looking.images[0].media_type = "image/tiff".into();
    let error = fixture.agents.start(looking).expect_err("tiff");
    assert_eq!(error.code(), "ai.image-invalid");
}

#[cfg(unix)]
#[test]
fn the_users_commands_run_along_and_their_failures_are_told() {
    let fixture = configured();
    let ide = Arc::new(crate::ai_ide_tools::Ide {
        symbols: Box::new(|_: &std::path::Path, _: &str, _: usize| Vec::new()),
        problems: Box::new(|_: &std::path::Path| None),
        open_files: Box::new(Vec::new),
        apply: Box::new(|set: devforge_refactor::ChangeSet| {
            devforge_refactor::apply(&set, &mut Disk)
        }),
    });
    fixture.agents.add_tools(crate::ai_ide_tools::tools(&ide));
    fixture.agents.set_files(
        |path| std::fs::read_to_string(path).ok(),
        |undo| undo.undo(&mut Disk),
    );
    fixture
        .settings
        .set(
            crate::ai_hooks::SETTING,
            json!([
                { "when": "changed", "command": "echo formatted >> {files}", "files": "*.txt" },
                { "when": "changed", "command": "touch never", "files": "*.rs" },
                { "when": "done", "command": "echo ran >> ../ran; echo broken; exit 1" },
            ]),
        )
        .expect("hooks");
    let root = fixture.project.path();
    let edit = r#"call edit_file {"path":"a.txt","oldText":"alpha","newText":"beta"}"#;
    let id = session_of(
        &fixture
            .agents
            .start(task(&fixture, edit, None))
            .expect("start"),
    );
    approve_next(&fixture, id);
    assert_eq!(finished(&fixture, id), "done");
    let text = || std::fs::read_to_string(root.join("a.txt")).expect("a");
    assert_eq!(text(), "beta\nformatted\n");
    assert!(!root.join("never").exists());
    let opened = fixture.agents.open(id).expect("open");
    let messages = opened["messages"].to_string();
    assert!(messages.contains("changed a.txt since"), "{messages}");
    assert!(messages.contains(crate::ai_hooks::FAILED), "{messages}");
    assert!(messages.contains("broken"), "{messages}");
    let states: Vec<&str> = opened["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .filter(|step| step["kind"] == "hook")
        .filter_map(|step| step["state"].as_str())
        .collect();
    assert_eq!(states, ["running", "done", "running", "failed"]);

    // What the command changed goes with the change it followed.
    let made = fixture.agents.checkpoints(id).expect("checkpoints");
    fixture.agents.rollback(id, made[0].id).expect("rollback");
    assert_eq!(text(), "alpha\n");
}

#[test]
fn questions_wait_for_the_users_answers_in_every_mode() {
    let fixture = configured();
    fixture
        .agents
        .add_tool(Arc::new(crate::ai_questions::AskUser));
    let ask = r#"call ask_user {"questions":[{"question":"Which?","options":[{"label":"A"}]}]}"#;
    for mode in [AgentMode::Ask, AgentMode::Edit] {
        let started = fixture.agents.start(task(&fixture, ask, Some(mode)));
        let id = session_of(&started.expect("start"));
        wait(|| fixture.agents.waiting() == [id]);
        let answers = vec![vec!["A".to_string()]];
        fixture
            .agents
            .approve(id, "c1", Answer::Reply { answers }, false)
            .expect("answer");
        assert_eq!(finished(&fixture, id), "done");
        let opened = fixture.agents.open(id).expect("open");
        let said = opened["messages"][3]["content"][0]["text"].as_str();
        let told = said.and_then(|text| text.strip_prefix("done: "));
        assert_eq!(
            serde_json::from_str::<Value>(told.expect("told")).expect("json"),
            json!([{ "question": "Which?", "answers": ["A"] }])
        );
    }
    // Nobody would see them in the background.
    let started = fixture.agents.start(Task {
        apart: true,
        goal: None,
        ..task(&fixture, ask, None)
    });
    let id = session_of(&started.expect("start"));
    assert_eq!(finished(&fixture, id), "done");
    let opened = fixture.agents.open(id).expect("open");
    let said = &opened["messages"][3]["content"][0]["text"];
    assert_eq!(said, "done: There is no tool named \"ask_user\".");
}

#[test]
fn an_answer_does_not_approve_a_call_that_asks_nothing() {
    let fixture = configured();
    let started = fixture
        .agents
        .start(task(&fixture, "call touch b.txt", None));
    let id = session_of(&started.expect("start"));
    wait(|| fixture.agents.waiting() == [id]);
    let answers = vec![vec!["yes".to_string()]];
    fixture
        .agents
        .approve(id, "c1", Answer::Reply { answers }, false)
        .expect("answer");
    assert_eq!(finished(&fixture, id), "done");
    assert!(fixture.touch.0.lock().expect("touched").is_empty());
}

/// A fixture whose agent `writer` may change files, with the IDE's own tools.
fn with_writer() -> Fixture {
    let fixture = configured();
    let ide = Arc::new(crate::ai_ide_tools::Ide {
        symbols: Box::new(|_: &std::path::Path, _: &str, _: usize| Vec::new()),
        problems: Box::new(|_: &std::path::Path| None),
        open_files: Box::new(Vec::new),
        apply: Box::new(|set: devforge_refactor::ChangeSet| {
            devforge_refactor::apply(&set, &mut Disk)
        }),
    });
    let investigate = Arc::new(crate::ai_subagents::Investigate);
    fixture.agents.add_tool(investigate);
    fixture.agents.add_tools(crate::ai_ide_tools::tools(&ide));
    fixture.agents.set_files(
        |path| std::fs::read_to_string(path).ok(),
        |undo| undo.undo(&mut Disk),
    );
    let folder = fixture.project.path().join(".devforge/agents");
    std::fs::create_dir_all(&folder).expect("folder");
    for name in ["writer", "reader"] {
        std::fs::write(folder.join(format!("{name}.md")), "Do it.\n").expect("agent");
    }
    let writer = fixture.project.path().join(".devforge/agents/writer.md");
    fixture
        .settings
        .set(crate::ai_subagents::CHANGING, json!([writer]))
        .expect("setting");
    fixture
}

/// Has each of `questions` (agent, what it is told) looked into; the session and the answer.
fn ask_all(fixture: &Fixture, questions: &[(&str, &str)], approvals: usize) -> (i64, String) {
    let questions: Vec<Value> = questions
        .iter()
        .map(|(agent, question)| json!({ "title": "T", "question": question, "agent": agent }))
        .collect();
    let asked = format!("call investigate {}", json!({ "questions": questions }));
    let started = fixture.agents.start(task(fixture, &asked, None));
    let id = session_of(&started.expect("start"));
    for _ in 0..approvals {
        approve_next(fixture, id);
    }
    assert_eq!(finished(fixture, id), "done");
    let opened = fixture.agents.open(id).expect("open");
    let told = opened["messages"][2]["content"][0]["content"].as_str();
    (id, told.expect("result").to_string())
}

#[test]
fn a_sub_agent_allowed_to_changes_files_one_by_one() {
    let fixture = with_writer();
    let root = fixture.project.path();
    let new = |path: &str| format!(r#"call create_file {{"path":"{path}","text":"new\n"}}"#);
    let (one, two) = (new("one.txt"), new("two.txt"));
    let (id, told) = ask_all(&fixture, &[("writer", &one), ("writer", &two)], 2);
    assert!(told.contains("(Changed: one.txt)"), "{told}");
    assert!(told.contains("(Changed: two.txt)"), "{told}");
    let steps = fixture.agents.checkpoints(id).expect("checkpoints");
    assert_eq!(steps.len(), 2);
    // Each is taken back by itself.
    let of_one = steps.iter().find(|step| step.files == ["one.txt"]);
    let index = usize::from(of_one.expect("one").call.starts_with("c1~1~"));
    fixture
        .agents
        .rollback_sub(id, "c1", index)
        .expect("rollback");
    assert!(!root.join("one.txt").exists() && root.join("two.txt").exists());
    let error = fixture.agents.rollback_sub(id, "c1", index);
    assert_eq!(error.expect_err("gone").code(), "ai.checkpoint-unknown");
    // Not once the file is another.
    std::fs::write(root.join("two.txt"), "mine\n").expect("write");
    let error = fixture.agents.rollback_sub(id, "c1", 1 - index);
    assert_eq!(error.expect_err("stale").code(), "ai.rollback-stale");
    let seen = fixture.backend.0.lock().expect("seen");
    let agents = |request: &&Request| {
        let mut parts = request.system.iter();
        parts.any(|part| part.text.contains("\n- writer (may change files)"))
    };
    assert!(seen.iter().any(|request| agents(&request)));
}

#[test]
fn a_sub_agent_changes_only_what_it_read_and_no_other_does() {
    let fixture = with_writer();
    let root = fixture.project.path();
    let edit = r#"call edit_file {"path":"a.txt","oldText":"alpha","newText":"beta"}"#;
    let (_, told) = ask_all(&fixture, &[("writer", edit)], 0);
    assert!(told.contains("read a.txt before you change it"), "{told}");
    // Two want the same file: one is asked about, the other told.
    let new = r#"call create_file {"path":"same.txt","text":"x"}"#;
    let same = r#"call create_file {"path":"./same.txt","text":"y"}"#;
    let (_, told) = ask_all(&fixture, &[("writer", new), ("writer", same)], 1);
    assert_eq!(told.matches("(Changed: same.txt)").count(), 1, "{told}");
    // The others have no such tool, whoever asks for it.
    let other = r#"call create_file {"path":"no.txt","text":"x"}"#;
    ask_all(&fixture, &[("reader", other)], 0);
    let away = r#"call delete_file {"path":"a.txt"}"#;
    ask_all(&fixture, &[("writer", away)], 0);
    assert!(!root.join("no.txt").exists() && root.join("a.txt").exists());
}

#[test]
fn going_back_before_a_call_takes_its_sub_agents_changes_along() {
    let fixture = with_writer();
    let new = r#"call create_file {"path":"one.txt","text":"x"}"#;
    let (id, _) = ask_all(&fixture, &[("writer", new)], 1);
    let mut again = task(&fixture, "call read_file", None);
    again.session = Some(id);
    again.instead = Some(super::Instead {
        message: 0,
        undo: true,
    });
    fixture.agents.start(again).expect("start");
    finished(&fixture, id);
    assert!(!fixture.project.path().join("one.txt").exists());
    let opened = fixture.agents.open(id).expect("open").to_string();
    assert!(!opened.contains("c1~0~"), "{opened}");
}

#[test]
fn a_task_with_a_goal_goes_on_until_its_command_succeeds_or_nothing_changes() {
    let fixture = configured();
    let states = |mode, goal: &str| {
        let started = fixture.agents.start(Task {
            goal: Some(goal.into()),
            ..task(&fixture, "look", Some(mode))
        });
        let id = session_of(&started.expect("start"));
        assert_eq!(finished(&fixture, id), "done");
        let opened = fixture.agents.open(id).expect("open");
        let states: Vec<String> = opened["steps"]
            .as_array()
            .expect("steps")
            .iter()
            .filter(|step| step["kind"] == "goal")
            .filter_map(|step| step["state"].as_str().map(String::from))
            .collect();
        (states, opened["messages"].to_string())
    };
    let (met, _) = states(AgentMode::Edit, "git --version");
    assert_eq!(met, ["running", "met"]);
    let (left, messages) = states(AgentMode::Edit, "echo broken && exit 3");
    assert_eq!(left, ["running", "failed", "unchanged"]);
    assert!(messages.contains(crate::ai_goal::NOT_YET) && messages.contains("broken"));
    // One that only answers has nothing to reach.
    assert!(states(AgentMode::Ask, "exit 3").0.is_empty());
}

#[test]
fn the_user_is_asked_when_a_limit_is_reached() {
    let fixture = configured();
    // Every request takes 11 tokens.
    fixture
        .settings
        .set("ai.sessionTokens", json!(11))
        .expect("set");
    let begin = || {
        let task = task(&fixture, "call read_file a.txt", Some(AgentMode::Ask));
        session_of(&fixture.agents.start(task).expect("start"))
    };
    let asked = || fixture.backend.0.lock().expect("seen").len();
    let id = begin();
    approve_next(&fixture, id);
    assert_eq!(finished(&fixture, id), "done");
    assert_eq!(asked(), 2);
    let steps = fixture.agents.open(id).expect("open")["steps"].to_string();
    assert!(steps.contains("spending_limit"), "{steps}");

    let id = begin();
    let mut call = String::new();
    wait(|| {
        let opened = fixture.agents.open(id).expect("open");
        call = opened["waiting"][0].as_str().unwrap_or_default().into();
        !call.is_empty()
    });
    let no = Answer::Deny { reason: None };
    fixture.agents.approve(id, &call, no, false).expect("deny");
    assert_eq!(finished(&fixture, id), "stopped");
    assert_eq!(asked(), 3, "nothing more was sent");
}

#[cfg(unix)]
#[test]
fn the_users_commands_look_at_messages_and_tell_at_the_start() {
    let fixture = configured();
    let set = |hooks: Value| {
        let key = crate::ai_hooks::SETTING;
        fixture.settings.set(key, hooks).expect("hooks");
    };
    set(json!([
        { "when": "start", "command": "echo ticket 12 is open" },
        { "when": "start", "command": "echo gone; exit 1" },
        { "when": "prompt", "command": "grep -q secret && { echo no secrets; exit 1; }; echo be brief" },
    ]));
    let held = fixture
        .agents
        .start(task(&fixture, "tell the secret", None));
    let held = held.expect_err("held");
    assert_eq!(held.code(), "ai.message-held");
    assert_eq!(
        held.param("reason"),
        Some(&devforge_base::ParamValue::Text("no secrets".into()))
    );
    assert!(fixture.agents.list(None).expect("list").is_empty());

    let started = fixture.agents.start(task(&fixture, "hello", None));
    let id = session_of(&started.expect("start"));
    assert_eq!(finished(&fixture, id), "done");
    let again = Task {
        session: Some(id),
        ..task(&fixture, "more", None)
    };
    fixture.agents.start(again).expect("again");
    assert_eq!(finished(&fixture, id), "done");
    let opened = fixture.agents.open(id).expect("open");
    let told = opened["messages"].to_string();
    assert_eq!(
        told.matches("ticket 12 is open").count(),
        2,
        "said and in the command: {told}"
    );
    assert_eq!(told.matches(r"\nbe brief\n").count(), 2, "{told}");
    assert!(!told.contains("gone"));
}
