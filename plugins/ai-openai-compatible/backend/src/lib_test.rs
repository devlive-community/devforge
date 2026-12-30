use std::collections::HashMap;
use std::sync::Mutex;

use devforge_ai::{Accumulator, FimRequest, Message, Options, Request};
use devforge_base::Result;
use devforge_process_sdk::{SendRequest, Sent, StreamEnd, StreamPart, StreamRequest};
use serde_json::{Value, json};

use super::{
    CUSTOM_FIM, CUSTOM_URL, CompatiblePlugin, EMBEDDINGS_URL, EmbedArgs, Env, FimArgs, LOCAL_URL,
    STEPFUN_BILLING, StreamArgs, accounts, answer, embed, endpoint, fim, host_of,
};

/// A request as sent: its address, body and headers.
type Sent3 = (String, String, Vec<(String, String)>);

/// A network answering from a script, settings and secrets in memory.
#[derive(Default)]
struct Fake {
    settings: HashMap<String, Value>,
    secrets: Mutex<HashMap<String, String>>,
    status: u16,
    events: Vec<String>,
    body: String,
    sent: Mutex<Vec<Sent3>>,
    notes: Mutex<Vec<Value>>,
}

impl Env for Fake {
    fn stream(
        &self,
        request: &StreamRequest,
        each: &mut dyn FnMut(StreamPart) -> bool,
    ) -> Result<StreamEnd> {
        self.sent.lock().expect("sent").push((
            request.url.clone(),
            request.body.clone().unwrap_or_default(),
            request.headers.clone(),
        ));
        if !each(StreamPart::Head {
            status: self.status,
            reason: String::new(),
            headers: vec![("retry-after".into(), "1".into())],
        }) {
            return Ok(StreamEnd::default());
        }
        if !(200..300).contains(&self.status) {
            each(StreamPart::Data(self.body.clone()));
            return Ok(StreamEnd::default());
        }
        for data in &self.events {
            if !each(StreamPart::Event {
                event: String::new(),
                data: data.clone(),
                id: None,
            }) {
                break;
            }
        }
        Ok(StreamEnd::default())
    }

    fn http(&self, request: &SendRequest) -> Result<Sent> {
        self.sent.lock().expect("sent").push((
            request.url.clone(),
            request.body.clone().unwrap_or_default(),
            request.headers.clone(),
        ));
        Ok(Sent {
            status: self.status,
            body: self.body.clone(),
            ..Sent::default()
        })
    }

    fn setting(&self, key: &str) -> Option<Value> {
        self.settings.get(key).cloned()
    }

    fn secret(&self, name: &str) -> Result<Option<String>> {
        Ok(self.secrets.lock().expect("secrets").get(name).cloned())
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<()> {
        self.secrets
            .lock()
            .expect("secrets")
            .insert(name.into(), value.into());
        Ok(())
    }

    fn delete_secret(&self, name: &str) -> Result<()> {
        self.secrets.lock().expect("secrets").remove(name);
        Ok(())
    }

    fn note(&self, _method: &str, params: Value) {
        self.notes.lock().expect("notes").push(params);
    }

    fn cancelled(&self) -> bool {
        false
    }
}

fn local() -> Fake {
    let mut fake = Fake {
        status: 200,
        ..Fake::default()
    };
    fake.settings
        .insert(LOCAL_URL.into(), json!("http://localhost:11434/v1/"));
    fake
}

fn args() -> StreamArgs {
    StreamArgs {
        stream: "ai-1".into(),
        model: "qwen2.5-coder".into(),
        request: Request {
            system: vec![],
            messages: vec![Message::user("hi")],
            tools: vec![],
            max_tokens: 100,
            options: Options::default(),
        },
    }
}

#[test]
fn endpoints_come_from_the_services_settings_and_keys() {
    let fake = local();
    let local = endpoint(&fake, "local").expect("local");
    assert_eq!(local.base, "http://localhost:11434/v1");
    assert_eq!(
        local.fim.as_deref(),
        Some("http://localhost:11434/v1/completions")
    );
    assert_eq!(local.key, None, "local models need no key");
    assert_eq!(
        endpoint(&fake, "deepseek").expect_err("no key").code(),
        "ai.signed-out"
    );
    assert_eq!(
        endpoint(&fake, "custom").expect_err("no address").code(),
        "ai.not-configured"
    );
    fake.set_secret("key:api.deepseek.com", "sk-1")
        .expect("secret");
    let deepseek = endpoint(&fake, "deepseek").expect("deepseek");
    assert_eq!(deepseek.key.as_deref(), Some("sk-1"));
    assert_eq!(
        deepseek.fim.as_deref(),
        Some("https://api.deepseek.com/beta/completions")
    );
    let mut custom = Fake::default();
    custom
        .settings
        .insert(CUSTOM_URL.into(), json!("https://llm.example.com/v1"));
    custom.settings.insert(CUSTOM_FIM.into(), json!(true));
    assert_eq!(
        endpoint(&custom, "custom").expect("custom").fim.as_deref(),
        Some("https://llm.example.com/v1/completions")
    );
    assert_eq!(host_of("http://user@[::1]:8080/v1").as_deref(), Some("::1"));
    assert_eq!(
        host_of("HTTPS://API.Example.com:443/x").as_deref(),
        Some("api.example.com")
    );
}

#[test]
fn an_answer_streams_its_chunks_as_deltas() {
    let mut fake = local();
    fake.events = vec![
        json!({ "model": "qwen2.5-coder", "choices": [{ "delta": { "content": "Hello" } }] })
            .to_string(),
        "not json".into(),
        json!({ "choices": [{ "delta": { "content": "!" }, "finish_reason": "stop" }] })
            .to_string(),
        json!({ "choices": [], "usage": { "prompt_tokens": 5, "completion_tokens": 2 } })
            .to_string(),
        "[DONE]".into(),
    ];
    let mut accumulator = Accumulator::new();
    let endpoint = endpoint(&fake, "local").expect("endpoint");
    answer(&fake, &endpoint, &args(), &|| false, &mut |deltas| {
        for delta in deltas {
            accumulator.push(delta).expect("delta");
        }
    })
    .expect("answer");
    let response = accumulator.finish().expect("response");
    assert_eq!(response.message.text(), "Hello!");
    assert_eq!(response.usage.output, 2);
    let sent = fake.sent.lock().expect("sent");
    assert_eq!(sent[0].0, "http://localhost:11434/v1/chat/completions");
    assert!(sent[0].2.iter().all(|(name, _)| name != "authorization"));
}

#[test]
fn refused_answers_are_the_ide_codes_and_keys_are_sent() {
    let fake = Fake {
        status: 429,
        body: json!({ "error": { "message": "slow" } }).to_string(),
        ..Fake::default()
    };
    fake.set_secret("key:api.openai.com", "sk-o")
        .expect("secret");
    let endpoint = endpoint(&fake, "openai").expect("endpoint");
    let error = answer(&fake, &endpoint, &args(), &|| false, &mut |_| {}).expect_err("limited");
    assert_eq!(error.code(), "ai.rate-limited");
    let sent = fake.sent.lock().expect("sent");
    assert!(
        sent[0]
            .2
            .contains(&("authorization".into(), "Bearer sk-o".into()))
    );
    assert!(sent[0].1.contains("max_completion_tokens"));
}

#[test]
fn a_stopped_answer_is_cancelled() {
    let mut fake = local();
    fake.events =
        vec![json!({ "model": "m", "choices": [{ "delta": { "content": "x" } }] }).to_string()];
    let endpoint = endpoint(&fake, "local").expect("endpoint");
    let error = answer(&fake, &endpoint, &args(), &|| true, &mut |_| {}).expect_err("stopped");
    assert!(error.is_cancelled());
}

#[test]
fn fill_in_the_middle_where_the_service_has_it() {
    let mut fake = local();
    fake.body = json!({ "choices": [{ "text": "b)" }] }).to_string();
    let request = FimArgs {
        model: "coder".into(),
        request: FimRequest {
            prefix: "f(a, ".into(),
            suffix: "\n".into(),
            max_tokens: 16,
            stop: vec![],
        },
    };
    let local = endpoint(&fake, "local").expect("endpoint");
    assert_eq!(
        fim(&fake, &local, &request).expect("fim"),
        json!({ "text": "b)" })
    );
    fake.set_secret("key:api.openai.com", "k").expect("secret");
    let openai = endpoint(&fake, "openai").expect("endpoint");
    assert_eq!(
        fim(&fake, &openai, &request).expect_err("none").code(),
        "ai.fim-unsupported"
    );
}

#[test]
fn keys_are_checked_kept_per_host_and_listed_by_service() {
    let fake = Fake {
        status: 200,
        body: json!({ "data": [] }).to_string(),
        ..Fake::default()
    };
    let account = accounts(
        &fake,
        "tokenSignIn",
        &json!({ "host": "API.deepseek.com", "token": " sk-abcd1234 " }),
    )
    .expect("sign in");
    assert_eq!(
        account,
        json!({ "id": "api.deepseek.com", "host": "api.deepseek.com", "login": "…1234" })
    );
    assert_eq!(
        fake.secret("key:api.deepseek.com")
            .expect("secret")
            .as_deref(),
        Some("sk-abcd1234")
    );
    assert_eq!(
        fake.sent.lock().expect("sent")[0].0,
        "https://api.deepseek.com/v1/models"
    );
    let listed = accounts(&fake, "accounts", &json!({ "service": "deepseek" })).expect("list");
    assert_eq!(listed.as_array().map(Vec::len), Some(1));
    let other = accounts(&fake, "accounts", &json!({ "service": "openai" })).expect("list");
    assert_eq!(other, json!([]));
    accounts(&fake, "signOut", &json!({ "id": "api.deepseek.com" })).expect("sign out");
    assert_eq!(fake.secret("key:api.deepseek.com").expect("secret"), None);
    assert_eq!(
        accounts(&fake, "accounts", &json!({ "service": "deepseek" })).expect("list"),
        json!([])
    );

    let refused = Fake {
        status: 401,
        body: "{}".into(),
        ..Fake::default()
    };
    let error = accounts(
        &refused,
        "tokenSignIn",
        &json!({ "host": "api.openai.com", "token": "bad" }),
    )
    .expect_err("refused");
    assert_eq!(error.code(), "ai.unauthorized");
    assert_eq!(refused.secret("key:api.openai.com").expect("secret"), None);
}

#[test]
fn the_provider_methods_follow_the_named_provider() {
    let mut fake = local();
    fake.body = json!({ "data": [{ "id": "llama3" }] }).to_string();
    let plugin = CompatiblePlugin::default();
    let models = plugin
        .provider(&fake, "models", json!({ "provider": "local" }))
        .expect("models");
    assert_eq!(models[0]["id"], "llama3");
    let error = plugin
        .provider(&fake, "models", json!({ "provider": "nobody" }))
        .expect_err("unknown");
    assert_eq!(error.code(), "ai.provider-unknown");
}

#[test]
fn stepfun_keys_are_checked_at_stepfun() {
    let fake = Fake {
        status: 200,
        body: json!({ "data": [{ "id": "step-3.5-flash" }] }).to_string(),
        ..Fake::default()
    };
    accounts(
        &fake,
        "tokenSignIn",
        &json!({ "host": "api.stepfun.com", "token": "k-step" }),
    )
    .expect("sign in");
    assert_eq!(
        fake.sent.lock().expect("sent")[0].0,
        "https://api.stepfun.com/v1/models"
    );
    let listed = accounts(&fake, "accounts", &json!({ "service": "stepfun" })).expect("list");
    assert_eq!(listed.as_array().map(Vec::len), Some(1));
    assert_eq!(
        accounts(
            &fake,
            "signInMethods",
            &json!({ "host": "api.stepfun.com" })
        )
        .expect("methods")["tokenPage"],
        "https://platform.stepfun.com/interface-key"
    );
}

#[test]
fn the_step_plan_is_used_at_its_own_address_with_the_same_key() {
    let mut fake = Fake {
        status: 200,
        body: json!({ "data": [] }).to_string(),
        ..Fake::default()
    };
    let key = json!({ "host": "api.stepfun.com", "token": "k-step" });
    accounts(&fake, "tokenSignIn", &key).expect("sign in");
    let base = |fake: &Fake| endpoint(fake, "stepfun").expect("endpoint").base;
    assert_eq!(base(&fake), "https://api.stepfun.com/v1");
    fake.settings.insert(STEPFUN_BILLING.into(), json!("plan"));
    assert_eq!(base(&fake), "https://api.stepfun.com/step_plan/v1");
    // Signing in looks there too, and an own address stays as it is.
    accounts(&fake, "tokenSignIn", &key).expect("sign in");
    let sent = fake.sent.lock().expect("sent").last().cloned();
    assert_eq!(
        sent.expect("sent").0,
        "https://api.stepfun.com/step_plan/v1/models"
    );
    fake.settings.insert(
        CUSTOM_URL.into(),
        json!("https://api.stepfun.com/step_plan/v1"),
    );
    let custom = endpoint(&fake, "custom").expect("custom");
    assert_eq!(custom.base, "https://api.stepfun.com/step_plan/v1");
    assert_eq!(custom.key.as_deref(), Some("k-step"));
}

#[test]
fn vectors_come_from_an_address_of_their_own_in_the_order_of_the_texts() {
    let mut fake = local();
    let args = EmbedArgs {
        model: "bge-m3".into(),
        texts: vec!["a".into(), "b".into()],
    };
    assert_eq!(
        endpoint(&fake, "embeddings")
            .expect_err("no address")
            .code(),
        "ai.not-configured"
    );
    fake.settings
        .insert(EMBEDDINGS_URL.into(), json!("https://vectors.example/v1/"));
    fake.body = json!({
        "data": [
            { "index": 1, "embedding": [3.0] },
            { "index": 0, "embedding": [1.0] }
        ],
        "usage": { "total_tokens": 5 }
    })
    .to_string();
    let service = endpoint(&fake, "embeddings").expect("endpoint");
    assert_eq!(service.base, "https://vectors.example/v1");
    assert_eq!(
        embed(&fake, &service, &args).expect("vectors"),
        json!({ "vectors": [[1.0], [3.0]], "tokens": 5 })
    );
    fake.body = json!({ "data": [{ "index": 0 }] }).to_string();
    assert_eq!(
        embed(&fake, &service, &args).expect_err("none").code(),
        "ai.stream-invalid"
    );
}
