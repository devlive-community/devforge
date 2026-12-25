use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;

use super::{
    Breakpoint, Request, Session, SessionEvent, SessionListener, SessionOptions, State, Step,
    WatchAccess,
};
use crate::client::{AdapterCommand, AdapterOptions, Connection};
use crate::fixture::fake_adapter;

#[derive(Default)]
struct Heard {
    events: Mutex<Vec<SessionEvent>>,
    changed: Condvar,
}

impl SessionListener for Heard {
    fn on(&self, event: SessionEvent) {
        self.events.lock().expect("lock").push(event);
        self.changed.notify_all();
    }
}

impl Heard {
    fn until(&self, what: &str, test: impl Fn(&[SessionEvent]) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut events = self.events.lock().expect("lock");
        while !test(&events) {
            assert!(Instant::now() < deadline, "waited for {what}: {events:?}");
            events = self
                .changed
                .wait_timeout(events, Duration::from_millis(50))
                .expect("wait")
                .0;
        }
    }

    fn output(&self) -> String {
        self.events
            .lock()
            .expect("lock")
            .iter()
            .filter_map(|e| match e {
                SessionEvent::Output { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }
}

fn options(program: &Path, extra: serde_json::Value) -> SessionOptions {
    let mut arguments = json!({ "program": program });
    if let Some(extra) = extra.as_object() {
        for (key, value) in extra {
            arguments[key] = value.clone();
        }
    }
    SessionOptions {
        adapter: AdapterOptions {
            name: "fake".into(),
            connection: Connection::Spawn(AdapterCommand {
                program: fake_adapter().to_path_buf(),
                args: Vec::new(),
                env: Vec::new(),
                cwd: std::env::temp_dir(),
            }),
            adapter_id: "fake".into(),
            start_timeout: Duration::from_secs(30),
        },
        request: Request::Launch,
        arguments,
        exceptions: None,
        start_timeout: Duration::from_secs(30),
    }
}

fn program(dir: &Path) -> PathBuf {
    let path = dir.join("program.txt");
    std::fs::write(&path, "one\ntwo\n\nfour\nfive\nsix\n").expect("write");
    path
}

fn at(line: u32) -> Breakpoint {
    Breakpoint {
        line,
        condition: None,
        log_message: None,
        hit_condition: None,
    }
}

fn stopped_at(session: &Session) -> u32 {
    let thread = session.stopped().expect("stopped").thread.expect("thread");
    session.stack(thread, 0).expect("stack")[0].line
}

#[test]
fn a_session_stops_at_breakpoints_steps_and_ends() {
    let dir = tempfile::tempdir().expect("temp");
    let path = program(dir.path());
    let heard = Arc::new(Heard::default());
    let breakpoints = BTreeMap::from([(
        path.clone(),
        vec![
            at(3),
            Breakpoint {
                log_message: Some("hi".into()),
                ..at(1)
            },
            at(40),
        ],
    )]);
    let session = Session::start(
        &options(&path, json!({})),
        breakpoints,
        Arc::clone(&heard) as Arc<dyn SessionListener>,
    )
    .expect("start");
    heard.until("the stop", |_| session.state() == State::Stopped);
    // The blank line's breakpoint moved to the next line; the one past the end is not set.
    let states = &session.breakpoints()[&path];
    assert!(states[0].verified);
    assert_eq!(states[0].actual_line, Some(4));
    assert!(!states[2].verified);
    assert_eq!(states[2].message.as_deref(), Some("no code at line 40"));
    let stopped = session.stopped().expect("stopped");
    assert_eq!(stopped.reason, "breakpoint");
    assert_eq!(stopped_at(&session), 4);
    assert!(heard.output().contains("log: hi"));
    // The adapter's default exception filter was turned on.
    assert_eq!(
        session
            .evaluate("filters", None, "repl")
            .expect("filters")
            .value,
        "uncaught"
    );

    let threads = session.threads().expect("threads");
    assert_eq!(threads[0].name, "main");
    let frames = session.stack(1, 0).expect("stack");
    assert_eq!(frames[0].path.as_deref(), Some(path.as_path()));
    assert_eq!(frames[1].path, None);
    assert_eq!(frames[1].hint.as_deref(), Some("subtle"));
    let scopes = session.scopes(frames[0].id).expect("scopes");
    let locals = session.variables(scopes[0].reference).expect("locals");
    assert_eq!(locals[0].value, "4");
    assert_eq!(locals[1].kind.as_deref(), Some("Obj"));
    let fields = session.variables(locals[1].reference).expect("fields");
    assert_eq!(fields[0].name, "field");
    assert_eq!(
        session
            .evaluate("abc", Some(frames[0].id), "watch")
            .expect("abc")
            .value,
        "cba"
    );
    assert_eq!(
        session
            .evaluate("boom", None, "watch")
            .expect_err("refused")
            .code(),
        "dap.request-failed"
    );

    session.step(1, Step::Over).expect("step");
    heard.until("the step", |_| {
        session.stopped().is_some_and(|s| s.reason == "step")
    });
    assert_eq!(stopped_at(&session), 5);

    // A breakpoint set while the program runs takes effect.
    let states = session.set_breakpoints(&path, vec![at(6)]).expect("set");
    assert!(states[0].verified);
    session.resume(1).expect("resume");
    heard.until("the second stop", |_| {
        session.stopped().is_some_and(|s| s.reason == "breakpoint")
    });
    assert_eq!(stopped_at(&session), 6);
    session.resume(1).expect("resume");
    heard.until("the end", |events| {
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::Ended { .. }))
    });
    assert_eq!(session.state(), State::Terminated);
    assert_eq!(session.exit_code(), Some(0));
    assert!(heard.output().contains("done"));
    assert!(!heard.output().contains("ignored"));
    let ended = heard
        .events
        .lock()
        .expect("lock")
        .iter()
        .filter(|e| matches!(e, SessionEvent::Ended { .. }))
        .count();
    assert_eq!(ended, 1);
}

#[test]
fn stopping_ends_the_session() {
    let dir = tempfile::tempdir().expect("temp");
    let path = program(dir.path());
    let heard = Arc::new(Heard::default());
    let session = Session::start(
        &options(&path, json!({ "stopOnEntry": true })),
        BTreeMap::new(),
        Arc::clone(&heard) as Arc<dyn SessionListener>,
    )
    .expect("start");
    heard.until("the entry stop", |_| session.state() == State::Stopped);
    assert_eq!(session.stopped().expect("stopped").reason, "entry");
    session.stop();
    assert!(session.ended());
    heard.until("the end", |events| {
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::Ended { .. }))
    });
}

#[test]
fn a_program_stops_when_a_watched_field_changes() {
    let dir = tempfile::tempdir().expect("temp");
    let path = program(dir.path());
    let heard = Arc::new(Heard::default());
    let session = Session::start(
        &options(&path, json!({ "stopOnEntry": true })),
        BTreeMap::new(),
        Arc::clone(&heard) as Arc<dyn SessionListener>,
    )
    .expect("start");
    heard.until("the entry stop", |_| session.state() == State::Stopped);
    assert!(session.can_watch());
    let refused = session
        .watch(10, "line", WatchAccess::Write)
        .expect_err("a local variable");
    assert_eq!(refused.code(), "dap.not-watchable");

    let watches = session
        .watch(11, "field", WatchAccess::Write)
        .expect("watch");
    assert_eq!(watches[0].description, "Obj.field : String");
    assert!(watches[0].verified);
    // Watched otherwise, not twice.
    let watches = session.watch(11, "field", WatchAccess::Read).expect("read");
    assert_eq!(watches.len(), 1);
    assert!(!watches[0].verified);
    session.resume(1).expect("resume");
    heard.until("the change", |_| {
        session
            .stopped()
            .is_some_and(|s| s.reason == "data breakpoint")
    });
    assert!(session.unwatch(&watches[0].id).expect("unwatch").is_empty());
    session.resume(1).expect("resume");
    heard.until("the end", |_| session.state() == State::Terminated);
}

#[test]
fn a_refused_launch_fails_the_start() {
    let dir = tempfile::tempdir().expect("temp");
    let path = program(dir.path());
    let error = Session::start(
        &options(&path, json!({ "fail": true })),
        BTreeMap::new(),
        Arc::new(Heard::default()),
    )
    .expect_err("refused");
    assert_eq!(error.code(), "dap.start-refused");
    assert_eq!(error.params()["reason"], "cannot launch it".into());
    assert_eq!(
        error.cause().expect("cause").params()["message"],
        "cannot launch it".into()
    );
}

#[test]
fn an_exceptions_message_is_told_once() {
    let id = "java.lang.NumberFormatException";
    let said = |description: &str| super::message(id, description);
    let expected = Some("For input string: \"x\"".to_string());
    assert_eq!(
        said(&format!("\"{id}: For input string: \"x\"\"")),
        expected
    );
    assert_eq!(said("For input string: \"x\""), expected);
    assert_eq!(said(id), None);
    assert_eq!(said(" "), None);
    assert_eq!(
        said(&format!("{id}s: other")),
        Some(format!("{id}s: other"))
    );
}
