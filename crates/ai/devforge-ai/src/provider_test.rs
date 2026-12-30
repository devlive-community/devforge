use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devforge_base::{CancellationToken, Error, PluginId, Result};

use super::{Ai, AiRole, Backend, ModelInfo, ProviderDef, RetryPolicy, Route, retriable};
use crate::model::{Delta, Effort, Message, Options, Request, StopReason};

/// Answers from a script: each attempt takes the next step.
struct Scripted {
    steps: Mutex<Vec<Step>>,
    attempts: AtomicU32,
    seen: Mutex<Vec<Request>>,
}

enum Step {
    Fail(Error),
    FailAfter(Vec<Delta>, Error),
    Answer(Vec<Delta>),
}

impl Scripted {
    fn new(steps: Vec<Step>) -> Arc<Self> {
        Arc::new(Self {
            steps: Mutex::new(steps.into_iter().rev().collect()),
            attempts: AtomicU32::new(0),
            seen: Mutex::new(Vec::new()),
        })
    }
}

impl Backend for Scripted {
    fn stream(
        &self,
        _provider: &ProviderDef,
        _model: &str,
        request: &Request,
        _token: &CancellationToken,
        sink: &mut dyn FnMut(Delta),
    ) -> Result<()> {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        self.seen.lock().expect("seen").push(request.clone());
        match self.steps.lock().expect("steps").pop() {
            Some(Step::Fail(error)) => Err(error),
            Some(Step::FailAfter(deltas, error)) => {
                deltas.into_iter().for_each(sink);
                Err(error)
            }
            Some(Step::Answer(deltas)) => {
                deltas.into_iter().for_each(sink);
                Ok(())
            }
            None => Err(Error::new("test.out-of-steps")),
        }
    }
}

fn answer(text: &str) -> Vec<Delta> {
    vec![
        Delta::Start { model: "m1".into() },
        Delta::Text {
            index: 0,
            text: text.into(),
        },
        Delta::Stop {
            reason: StopReason::EndTurn,
        },
    ]
}

fn provider(dynamic: bool) -> ProviderDef {
    ProviderDef {
        id: "com.example.ai.p".into(),
        plugin: PluginId::parse("com.example.ai").expect("id"),
        title: "provider.title".into(),
        implementation: "provider".into(),
        models: vec![ModelInfo {
            id: "m1".into(),
            title: None,
            context: 200_000,
            max_output: 8192,
            capabilities: vec![],
            efforts: vec![],
        }],
        dynamic_models: dynamic,
        hosts: vec![],
    }
}

fn ai(backend: Arc<Scripted>) -> Ai {
    let ai = Ai::new(backend).with_retry(RetryPolicy {
        attempts: 3,
        base: Duration::from_millis(5),
        max: Duration::from_millis(50),
    });
    ai.add(provider(false));
    ai
}

fn route() -> Route {
    Route {
        provider: "com.example.ai.p".into(),
        model: "m1".into(),
        effort: Some(Effort::High),
    }
}

fn request() -> Request {
    Request {
        system: vec![],
        messages: vec![Message::user("hi")],
        tools: vec![],
        max_tokens: 100,
        options: Options::default(),
    }
}

#[test]
fn a_request_streams_its_deltas_and_answers_the_message() {
    let backend = Scripted::new(vec![Step::Answer(answer("hello"))]);
    let ai = ai(Arc::clone(&backend));
    let mut seen = Vec::new();
    let response = ai
        .run(&route(), &request(), &CancellationToken::new(), &mut |d| {
            seen.push(d.clone());
        })
        .expect("run");
    assert_eq!(response.message.text(), "hello");
    assert_eq!(seen.len(), 3);
    assert_eq!(
        backend.seen.lock().expect("seen")[0].options.effort,
        Some(Effort::High),
        "the route's effort is asked for"
    );
}

#[test]
fn failures_worth_retrying_are_retried_before_anything_is_shown() {
    let backend = Scripted::new(vec![
        Step::Fail(Error::new("ai.overloaded")),
        Step::Fail(Error::new("ai.rate-limited").with("retryAfterMs", 10)),
        Step::Answer(answer("third time")),
    ]);
    let ai = ai(Arc::clone(&backend));
    let response = ai
        .run(&route(), &request(), &CancellationToken::new(), &mut |_| {})
        .expect("run");
    assert_eq!(response.message.text(), "third time");
    assert_eq!(backend.attempts.load(Ordering::SeqCst), 3);
}

#[test]
fn nothing_is_retried_once_shown_or_when_retrying_cannot_help() {
    let shown = Scripted::new(vec![
        Step::FailAfter(answer("half")[..2].to_vec(), Error::new("ai.overloaded")),
        Step::Answer(answer("again")),
    ]);
    let error = ai(Arc::clone(&shown))
        .run(&route(), &request(), &CancellationToken::new(), &mut |_| {})
        .expect_err("shown");
    assert_eq!(error.code(), "ai.overloaded");
    assert_eq!(shown.attempts.load(Ordering::SeqCst), 1);

    let unauthorized = Scripted::new(vec![Step::Fail(Error::new("ai.unauthorized"))]);
    let error = ai(Arc::clone(&unauthorized))
        .run(&route(), &request(), &CancellationToken::new(), &mut |_| {})
        .expect_err("unauthorized");
    assert_eq!(error.code(), "ai.unauthorized");
    assert_eq!(unauthorized.attempts.load(Ordering::SeqCst), 1);

    let busy = Scripted::new(vec![
        Step::Fail(Error::new("ai.overloaded")),
        Step::Fail(Error::new("ai.overloaded")),
        Step::Fail(Error::new("ai.overloaded")),
        Step::Answer(answer("never")),
    ]);
    let error = ai(Arc::clone(&busy))
        .run(&route(), &request(), &CancellationToken::new(), &mut |_| {})
        .expect_err("gave up");
    assert_eq!(error.code(), "ai.overloaded");
    assert_eq!(busy.attempts.load(Ordering::SeqCst), 3);
}

#[test]
fn a_cancelled_run_stops_waiting() {
    let backend = Scripted::new(vec![Step::Fail(
        Error::new("ai.rate-limited").with("retryAfterMs", 60_000),
    )]);
    let ai = Ai::new(Arc::clone(&backend) as Arc<dyn Backend>).with_retry(RetryPolicy {
        attempts: 3,
        base: Duration::from_millis(5),
        max: Duration::from_secs(60),
    });
    ai.add(provider(false));
    let token = CancellationToken::new();
    let canceller = {
        let token = token.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            token.cancel();
        })
    };
    let started = std::time::Instant::now();
    let error = ai
        .run(&route(), &request(), &token, &mut |_| {})
        .expect_err("cancelled");
    canceller.join().expect("canceller");
    assert!(error.is_cancelled());
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn roles_route_to_what_the_user_chose() {
    let ai = ai(Scripted::new(vec![]));
    let missing = ai.route(AiRole::Chat, None).expect_err("not configured");
    assert_eq!(missing.code(), "ai.not-configured");
    assert_eq!(
        ai.route(AiRole::Chat, Some(&route())).expect("route"),
        route()
    );
    let mut other = route();
    other.model = "m9".into();
    assert_eq!(
        ai.route(AiRole::Chat, Some(&other))
            .expect_err("model")
            .code(),
        "ai.model-unknown"
    );
    ai.add(provider(true));
    assert!(
        ai.route(AiRole::Chat, Some(&other)).is_ok(),
        "a provider listing models in code takes any"
    );
    other.provider = "nobody".into();
    assert_eq!(
        ai.route(AiRole::Chat, Some(&other))
            .expect_err("provider")
            .code(),
        "ai.provider-unknown"
    );
    ai.remove_plugin(&PluginId::parse("com.example.ai").expect("id"));
    assert!(ai.providers().is_empty());
}

#[test]
fn only_transient_failures_count_as_retriable() {
    assert!(retriable(&Error::new("ai.provider-unavailable")));
    assert!(retriable(
        &Error::new("download.network").with("reason", "timeout")
    ));
    assert!(!retriable(
        &Error::new("download.network").with("reason", "host-not-found")
    ));
    assert!(!retriable(&Error::new("ai.refused")));
}

/// Fills in from a script and lists one model in code.
struct Filler {
    answers: Mutex<Vec<Result<String>>>,
}

impl Backend for Filler {
    fn stream(
        &self,
        _provider: &ProviderDef,
        _model: &str,
        _request: &Request,
        _token: &CancellationToken,
        _sink: &mut dyn FnMut(Delta),
    ) -> Result<()> {
        Err(Error::new("test.unused"))
    }

    fn fim(
        &self,
        _provider: &ProviderDef,
        _model: &str,
        _request: &crate::model::FimRequest,
        _token: &CancellationToken,
    ) -> Result<String> {
        self.answers
            .lock()
            .expect("answers")
            .pop()
            .unwrap_or_else(|| Err(Error::new("test.out-of-steps")))
    }

    fn models(&self, _provider: &ProviderDef) -> Result<Vec<ModelInfo>> {
        let mut listed = provider(true).models;
        listed.push(ModelInfo {
            id: "local-coder".into(),
            title: None,
            context: 32_000,
            max_output: 2048,
            capabilities: vec![super::Capability::Fim],
            efforts: vec![],
        });
        Ok(listed)
    }
}

#[test]
fn fill_in_the_middle_is_retried_and_refused_for_models_without_it() {
    let filler = Arc::new(Filler {
        answers: Mutex::new(vec![Ok("x + 1".into()), Err(Error::new("ai.overloaded"))]),
    });
    let ai = Ai::new(Arc::clone(&filler) as Arc<dyn Backend>).with_retry(RetryPolicy {
        attempts: 3,
        base: Duration::from_millis(1),
        max: Duration::from_millis(5),
    });
    ai.add(provider(true));
    let request = crate::model::FimRequest {
        prefix: "let y = ".into(),
        suffix: ";".into(),
        max_tokens: 64,
        stop: vec![],
    };
    let mut local = route();
    local.model = "local-coder".into();
    assert_eq!(
        ai.fim(&local, &request, &CancellationToken::new())
            .expect("fim"),
        "x + 1"
    );
    let error = ai
        .fim(&route(), &request, &CancellationToken::new())
        .expect_err("m1 has no fim");
    assert_eq!(error.code(), "ai.fim-unsupported");
    let ids: Vec<String> = ai
        .models("com.example.ai.p")
        .expect("models")
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(
        ids,
        ["m1", "local-coder"],
        "declared first, listed ones not repeated"
    );
}

/// Answers the vectors it is given, one lot after the other.
struct Embedder(Mutex<Vec<Result<Vec<Vec<f32>>>>>);

impl Backend for Embedder {
    fn stream(
        &self,
        _: &ProviderDef,
        _: &str,
        _: &Request,
        _: &CancellationToken,
        _: &mut dyn FnMut(Delta),
    ) -> Result<()> {
        Ok(())
    }

    fn embed(
        &self,
        _: &ProviderDef,
        _: &str,
        _: &[String],
        _: &CancellationToken,
    ) -> Result<crate::model::Embeddings> {
        let vectors = self.0.lock().expect("answers").remove(0)?;
        Ok(crate::model::Embeddings { vectors, tokens: 3 })
    }
}

#[test]
fn vectors_are_retried_and_have_to_fit_the_texts() {
    let ai = Ai::new(Arc::new(Embedder(Mutex::new(vec![
        Err(Error::new("ai.overloaded")),
        Ok(vec![vec![1.0, 2.0], vec![3.0, 4.0]]),
        Ok(vec![vec![1.0, 2.0]]),
        Ok(vec![vec![1.0, 2.0], vec![3.0]]),
    ]))))
    .with_retry(RetryPolicy {
        attempts: 2,
        base: Duration::from_millis(1),
        max: Duration::from_millis(5),
    });
    ai.add(provider(true));
    let texts = ["a".to_string(), "b".to_string()];
    let token = CancellationToken::new();
    let mut listed = route();
    let refused = ai.embed(&listed, &texts, &token).expect_err("m1 cannot");
    assert_eq!(refused.code(), "ai.embedding-unsupported");
    listed.model = "vectors".into();
    let made = ai.embed(&listed, &texts, &token).expect("vectors");
    assert_eq!((made.vectors.len(), made.tokens), (2, 3));
    for _ in 0..2 {
        let odd = ai.embed(&listed, &texts, &token).expect_err("odd");
        assert_eq!(odd.code(), "ai.stream-invalid");
    }
}
