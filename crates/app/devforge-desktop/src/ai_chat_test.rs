use std::sync::{Arc, Mutex};
use std::time::Duration;

use devforge_ai::{Ai, Backend, Block, Delta, ModelInfo, ProviderDef, Request, Role, StopReason};
use devforge_base::{CancellationToken, PluginId, Result};
use devforge_store::Store;
use serde_json::json;

use super::{Chat, Question};
use crate::ai_context::{AiContext, Mention};
use crate::ai_egress::{Egress, ROLES};
use crate::settings::SettingsService;

/// Answers with what it was asked last, or waits to be stopped when asked to.
#[derive(Default)]
struct Parrot(Mutex<Vec<Request>>);

impl Backend for Parrot {
    fn stream(
        &self,
        _provider: &ProviderDef,
        _model: &str,
        request: &Request,
        token: &CancellationToken,
        sink: &mut dyn FnMut(Delta),
    ) -> Result<()> {
        self.0.lock().expect("seen").push(request.clone());
        let asked = request
            .messages
            .last()
            .map(devforge_ai::Message::text)
            .unwrap_or_default();
        sink(Delta::Start { model: "m".into() });
        sink(Delta::Text {
            index: 0,
            text: "you said: ".into(),
        });
        if asked.contains("wait") {
            while !token.is_cancelled() {
                std::thread::sleep(Duration::from_millis(5));
            }
            return Err(devforge_base::Error::cancelled());
        }
        sink(Delta::Text {
            index: 0,
            text: asked.lines().last().unwrap_or_default().to_string(),
        });
        sink(Delta::BlockEnd { index: 0 });
        sink(Delta::Stop {
            reason: StopReason::EndTurn,
        });
        Ok(())
    }
}

fn setup() -> (Arc<Chat>, Arc<SettingsService>, Arc<Parrot>) {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let store = Arc::new(Store::in_memory().expect("store"));
    let egress = Arc::new(Egress::new(Arc::clone(&settings), Arc::clone(&store)).expect("egress"));
    let parrot = Arc::new(Parrot::default());
    let ai = Arc::new(Ai::new(Arc::clone(&parrot) as Arc<dyn Backend>));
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
    let chat =
        Arc::new(Chat::new(store, ai, egress, Arc::new(AiContext::default())).expect("chat"));
    (chat, settings, parrot)
}

fn question(conversation: Option<i64>, text: &str) -> Question {
    Question {
        conversation,
        workspace: None,
        text: text.into(),
        mentions: vec![],
        items: vec![],
        route: None,
    }
}

fn wait_for(chat: &Chat, id: i64, count: usize) -> Vec<super::ChatMessage> {
    for _ in 0..400 {
        let messages = chat.messages(id).expect("messages");
        if messages.len() >= count && !super::lock(&chat.running).contains_key(&id) {
            return messages;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no answer");
}

#[test]
fn questions_need_the_chat_role() {
    let (chat, _settings, _parrot) = setup();
    assert_eq!(
        chat.send(question(None, "hi")).expect_err("no role").code(),
        "ai.not-configured"
    );
    assert_eq!(
        chat.send(question(None, "  ")).expect_err("empty").code(),
        "ai.question-empty"
    );
}

#[test]
fn conversations_keep_questions_and_answers() {
    let (chat, settings, parrot) = setup();
    settings
        .set(
            ROLES,
            json!({ "chat": { "provider": "com.example.ai.p", "model": "m", "effort": "low" } }),
        )
        .expect("set");
    let sent = chat
        .send(question(None, "first question\nhello"))
        .expect("sent");
    let id = sent["conversation"].as_i64().expect("id");
    let messages = wait_for(&chat, id, 2);
    assert_eq!(messages[1].role, Role::Assistant);
    assert_eq!(messages[1].content, vec![Block::text("you said: hello")]);
    assert_eq!(messages[1].meta["model"], "m");
    assert_eq!(chat.list(None).expect("list")[0].title, "first question");

    chat.send(question(Some(id), "again")).expect("sent");
    let messages = wait_for(&chat, id, 4);
    let seen = parrot.0.lock().expect("seen");
    let last = seen.last().expect("request");
    assert_eq!(last.messages.len(), 3, "the history goes with the question");
    assert_eq!(last.max_tokens, 16_000);
    assert_eq!(last.options.effort, Some(devforge_ai::Effort::Low));
    drop(seen);
    assert_eq!(messages[3].content, vec![Block::text("you said: again")]);

    chat.rename(id, "Renamed").expect("rename");
    assert_eq!(chat.list(None).expect("list")[0].title, "Renamed");
    chat.delete(id).expect("delete");
    assert!(chat.list(None).expect("list").is_empty());
    assert_eq!(
        chat.messages(id).expect_err("gone").code(),
        "ai.conversation-unknown"
    );
}

#[test]
fn a_stopped_answer_keeps_what_was_written() {
    let (chat, settings, _parrot) = setup();
    settings
        .set(
            ROLES,
            json!({ "chat": { "provider": "com.example.ai.p", "model": "m" } }),
        )
        .expect("set");
    let id = chat.send(question(None, "wait for me")).expect("sent")["conversation"]
        .as_i64()
        .expect("id");
    assert_eq!(
        chat.send(question(Some(id), "more"))
            .expect_err("busy")
            .code(),
        "ai.answer-running"
    );
    std::thread::sleep(Duration::from_millis(30));
    chat.stop(id);
    let messages = wait_for(&chat, id, 2);
    assert_eq!(messages[1].content, vec![Block::text("you said: ")]);
    assert_eq!(messages[1].meta["stopped"], true);
}

#[test]
fn mentions_reach_the_model_as_context() {
    let (chat, settings, parrot) = setup();
    settings
        .set(
            ROLES,
            json!({ "chat": { "provider": "com.example.ai.p", "model": "m" } }),
        )
        .expect("set");
    let dir = tempfile::tempdir().expect("dir");
    std::fs::write(dir.path().join("a.rs"), "fn a() {}\n").expect("write");
    let mut asked = question(None, "what is a");
    asked.workspace = Some(dir.path().to_path_buf());
    asked.mentions = vec![Mention {
        mention: "file".into(),
        argument: Some("a.rs".into()),
        after: None,
    }];
    let mut unread = asked.clone();
    unread.mentions[0].argument = Some("missing.rs".into());
    chat.send(unread).expect_err("no such file");
    let sent = chat.send(asked).expect("sent");
    assert_eq!(sent["conversation"], 1, "the failed one left nothing");
    assert_eq!(sent["meta"]["context"][0]["title"], "a.rs");
    wait_for(&chat, sent["conversation"].as_i64().expect("id"), 2);
    let seen = parrot.0.lock().expect("seen");
    let first = seen[0].messages[0].content.first().expect("context block");
    assert!(
        matches!(first, Block::Text { text } if text.contains("<context kind=\"file\" title=\"a.rs\"") && text.contains("fn a() {}"))
    );
}
