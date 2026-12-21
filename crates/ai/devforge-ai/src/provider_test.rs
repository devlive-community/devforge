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
