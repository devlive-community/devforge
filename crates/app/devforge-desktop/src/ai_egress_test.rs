use std::sync::{Arc, Mutex};

use devforge_ai::{
    AgentMode, Ai, Backend, Block, Delta, Layer, Message, ModelInfo, ProviderDef, Request, Route,
    StopReason,
};
use devforge_base::{CancellationToken, PluginId, Result};
use devforge_store::Store;
use serde_json::json;

use super::{AGENT_MODE, Egress, Exchange, PROJECT_IGNORE, PROJECT_POLICY, SAVE_BODIES, TERMINAL};
use crate::settings::SettingsService;

/// Answers "ok" and keeps what it was sent.
#[derive(Default)]
struct Echo(Mutex<Vec<Request>>);

impl Backend for Echo {
    fn stream(
        &self,
        _provider: &ProviderDef,
        _model: &str,
        request: &Request,
        _token: &CancellationToken,
        sink: &mut dyn FnMut(Delta),
    ) -> Result<()> {
        self.0.lock().expect("seen").push(request.clone());
        if request.messages[0].text() == "fail" {
            return Err(devforge_base::Error::new("ai.signed-out").with("provider", "Example"));
        }
        sink(Delta::Start { model: "m".into() });
        sink(Delta::Text {
            index: 0,
            text: "ok".into(),
        });
        sink(Delta::BlockEnd { index: 0 });
        sink(Delta::Stop {
            reason: StopReason::EndTurn,
        });
        Ok(())
    }
}

fn setup() -> (Egress, Arc<SettingsService>, Ai, Arc<Echo>) {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let egress = Egress::new(
        Arc::clone(&settings),
        Arc::new(Store::in_memory().expect("store")),
    )
    .expect("egress");
    let echo = Arc::new(Echo::default());
    let ai = Ai::new(Arc::clone(&echo) as Arc<dyn Backend>);
    ai.add(ProviderDef {
        id: "com.example.ai.p".into(),
        plugin: PluginId::parse("com.example.ai").expect("id"),
        title: "p".into(),
        implementation: "provider".into(),
        models: vec![ModelInfo {
            id: "m".into(),
            title: None,
            context: 1000,
            max_output: 100,
            capabilities: vec![],
            efforts: vec![],
        }],
        dynamic_models: false,
        hosts: vec![],
    });
    (egress, settings, ai, echo)
}

fn route() -> Route {
    Route {
        provider: "com.example.ai.p".into(),
        model: "m".into(),
        effort: None,
    }
}

fn request(text: &str) -> Request {
    Request {
        system: vec![],
        messages: vec![Message::user(text)],
        tools: vec![],
        max_tokens: 10,
        options: Default::default(),
    }
}

#[test]
fn the_project_layer_narrows_and_its_commands_wait_for_trust() {
    let (egress, settings, _ai, _echo) = setup();
    let dir = tempfile::tempdir().expect("dir");
    std::fs::create_dir_all(dir.path().join(".devforge")).expect("dir");
    std::fs::write(
        dir.path().join(PROJECT_POLICY),
        "agentMode = \"plan\"\nterminal = [\"cargo test\"]\n",
    )
    .expect("write");
    settings.set(AGENT_MODE, json!("auto")).expect("set");
    settings.set(TERMINAL, json!(["git status"])).expect("set");
    let policy = egress.policy(Some(dir.path())).expect("policy");
    assert_eq!(policy.agent_mode, AgentMode::Plan);
    assert_eq!(policy.terminal, vec!["git status".to_string()]);
    egress.set_trusted(dir.path(), true).expect("trust");
    assert!(egress.trusted(dir.path()).expect("trusted"));
    assert_eq!(
        egress
            .policy(Some(dir.path()))
            .expect("policy")
            .terminal
            .len(),
        2
    );

    std::fs::write(dir.path().join(PROJECT_POLICY), "mystery = 1\n").expect("write");
    assert_eq!(
        egress.policy(Some(dir.path())).expect_err("invalid").code(),
        "ai.policy-invalid"
    );
}

#[test]
fn requests_are_gated_redacted_and_recorded() {
    let (egress, settings, ai, echo) = setup();
    let dir = tempfile::tempdir().expect("dir");
    std::fs::create_dir_all(dir.path().join(".devforge")).expect("dir");
    std::fs::write(dir.path().join(PROJECT_IGNORE), "internal/\n").expect("write");
    std::fs::write(dir.path().join(".gitignore"), "target/\n").expect("write");
    let exchange = |files: &[&str]| Exchange {
        workspace: Some(dir.path().to_path_buf()),
        role: "chat".into(),
        files: files.iter().map(|f| f.to_string()).collect(),
    };
    let token = CancellationToken::new();
    for blocked in ["internal/plan.md", "target/x.class:1-4", ".env"] {
        let error = egress
            .send(
                &ai,
                &exchange(&[blocked]),
                &route(),
                &request("hi"),
                &token,
                &mut |_| {},
            )
            .expect_err(blocked);
        assert_eq!(error.code(), "ai.policy-blocked");
    }
    settings.set(SAVE_BODIES, json!(true)).expect("set");
    let sent = egress
        .send(
            &ai,
            &exchange(&["src/a.rs:3-9"]),
            &route(),
            &request("key AKIAABCDEFGHIJKLMNOP"),
            &token,
            &mut |_| {},
        )
        .expect("sent");
    assert_eq!(sent.response.message.content, vec![Block::text("ok")]);
    assert_eq!(sent.redactions["aws-access-key"], 1);
    assert_eq!(
        echo.0.lock().expect("seen")[0].messages[0].text(),
        "key [REDACTED:aws-access-key]"
    );
    let log = egress.audit(10).expect("audit");
    assert_eq!(
        log.len(),
        1,
        "refused requests are not sent, so not recorded"
    );
    assert_eq!(
        (log[0].role.as_str(), log[0].outcome.as_str()),
        ("chat", "ok")
    );
    assert_eq!(log[0].files, vec!["src/a.rs:3-9".to_string()]);
    assert_eq!(log[0].redactions["aws-access-key"], 1);
    let body = log[0].body.as_ref().expect("saved body");
    assert_eq!(body["answer"], "ok");
    assert!(!body.to_string().contains("AKIAABCDEFGHIJKLMNOP"));
    assert!(log[0].params.is_empty());
    egress
        .send(
            &ai,
            &exchange(&[]),
            &route(),
            &request("fail"),
            &token,
            &mut |_| {},
        )
        .expect_err("signed out");
    let log = egress.audit(10).expect("audit");
    assert_eq!(log[0].outcome, "ai.signed-out");
    assert_eq!(
        serde_json::to_value(&log[0].params).expect("params"),
        json!({ "provider": "Example" }),
        "a failure keeps what its message needs"
    );
    egress.clear_audit().expect("clear");
    assert!(egress.audit(10).expect("audit").is_empty());
}

#[test]
fn an_organization_can_close_everything() {
    let (egress, _settings, ai, _echo) = setup();
    egress.set_organization(Some(Layer {
        providers: Some(vec!["org.only".into()]),
        ..Layer::default()
    }));
    let error = egress
        .send(
            &ai,
            &Exchange {
                role: "chat".into(),
                ..Exchange::default()
            },
            &route(),
            &request("hi"),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .expect_err("not allowed");
    assert_eq!(error.code(), "ai.provider-not-allowed");
    assert!(
        egress
            .policy(None)
            .expect("policy")
            .locked
            .contains("providers")
    );
    egress.set_organization(None);
    assert!(
        egress
            .policy(None)
            .expect("policy")
            .allows("com.example.ai.p")
            .is_ok()
    );
}

#[test]
fn finished_records_are_told_without_their_bodies() {
    let (egress, settings, ai, _) = setup();
    settings.set(SAVE_BODIES, json!(true)).expect("set");
    let told = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = Arc::clone(&told);
    egress.set_audited(Arc::new(move |record| {
        seen.lock().expect("told").push(record.clone());
    }));
    let exchange = Exchange {
        workspace: None,
        role: "chat".into(),
        files: vec!["src/a.rs:1-2".into()],
    };
    let token = CancellationToken::new();
    egress
        .send(
            &ai,
            &exchange,
            &route(),
            &request("hi"),
            &token,
            &mut |_| {},
        )
        .expect("sent");
    egress
        .send(
            &ai,
            &exchange,
            &route(),
            &request("fail"),
            &token,
            &mut |_| {},
        )
        .expect_err("signed out");
    let told = told.lock().expect("told").clone();
    let outcomes: Vec<&str> = told.iter().map(|r| r.outcome.as_str()).collect();
    assert_eq!(outcomes, ["ok", "ai.signed-out"]);
    assert_eq!(told[0].files, vec!["src/a.rs:1-2".to_string()]);
    assert!(
        told.iter().all(|r| r.body.is_none()),
        "bodies stay on the machine"
    );
    assert!(egress.audit(1).expect("audit")[0].body.is_some());
    assert_eq!(egress.organization(), None);
    egress.set_organization(Some(Layer {
        hosts: Some(vec!["gw.corp.com".into()]),
        ..Layer::default()
    }));
    assert_eq!(
        egress.policy(None).expect("policy").hosts,
        Some(vec!["gw.corp.com".to_string()])
    );
}
