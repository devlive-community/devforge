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
        let last = request.messages.last().expect("message");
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
        let mut words = task.split_whitespace().skip_while(|w| *w != "call").skip(1);
        let (tool, path) = (
            words.next().unwrap_or("read_file"),
            words.next().unwrap_or("a.txt"),
        );
        sink(Delta::ToolUseStart {
            index: 0,
            id: "c1".into(),
            name: tool.into(),
        });
        sink(Delta::ToolInput {
            index: 0,
            json: json!({ "path": path }).to_string(),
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
            capabilities: vec![],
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
    assert_eq!(steps[0]["kind"], "call");
    assert_eq!(steps[0]["decision"], "allow");
    assert_eq!(steps[1]["kind"], "result");
    // The first request offered every tool of the mode.
    let seen = fixture.backend.0.lock().expect("seen");
    let mut names: Vec<&str> = seen[0].tools.iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["list_dir", "read_file", "touch"]);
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
