use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_base::Result;
use serde_json::{Value, json};

use super::Lanes;
use crate::context::Cx;
use crate::jsonrpc::{RpcId, RpcMessage};
use crate::serve::Plugin;
use crate::serve::UiCaller;
use crate::serve::tests::Ide;

const APART: Lanes = Lanes {
    threads: 4,
    events_apart: true,
    grow: true,
};

/// Sleeps as asked, and writes down when each call starts and ends.
#[derive(Default)]
struct Sleeper {
    log: Arc<Mutex<Vec<String>>>,
}

impl Sleeper {
    fn note(&self, what: String) {
        self.log.lock().expect("log").push(what);
    }

    fn nap(&self, name: &str, millis: u64) {
        self.note(format!("start {name}"));
        std::thread::sleep(Duration::from_millis(millis));
        self.note(format!("end {name}"));
    }
}

impl Plugin for Sleeper {
    fn activate(&self, _cx: &Cx) -> Result<()> {
        self.nap("activate", 200);
        Ok(())
    }

    fn deactivate(&self, _cx: &Cx) -> Result<()> {
        self.nap("deactivate", 0);
        Ok(())
    }

    fn event(&self, cx: &Cx, topic: &str, _event: Value) {
        let _ = cx.emit(None, "event", json!(topic));
    }

    fn ui_request(
        &self,
        _cx: &Cx,
        _caller: &UiCaller,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        self.nap(method, params["ms"].as_u64().unwrap_or(0));
        Ok(json!(method))
    }
}

fn start(lanes: Lanes) -> (Ide, Arc<Mutex<Vec<String>>>) {
    let plugin = Sleeper::default();
    let log = Arc::clone(&plugin.log);
    (Ide::shared(Arc::new(plugin), lanes), log)
}

fn answered(message: &RpcMessage) -> i64 {
    match message {
        RpcMessage::Response {
            id: Some(RpcId::Number(id)),
            ..
        } => *id,
        other => panic!("expected an answer, got {other:?}"),
    }
}

#[test]
fn requests_run_at_the_same_time() {
    let (mut ide, _) = start(APART);
    let began = Instant::now();
    ide.ui(1, "a", json!({ "ms": 400 }));
    ide.ui(2, "b", json!({ "ms": 400 }));
    let mut ids = vec![answered(&ide.next()), answered(&ide.next())];
    ids.sort_unstable();
    assert_eq!(ids, vec![1, 2]);
    assert!(
        began.elapsed() < Duration::from_millis(750),
        "{:?}",
        began.elapsed()
    );
    ide.finish();
}

#[test]
fn a_slow_request_does_not_hold_up_the_next() {
    let (mut ide, _) = start(APART);
    ide.ui(1, "slow", json!({ "ms": 1500 }));
    ide.ui(2, "fast", json!({}));
    let began = Instant::now();
    assert_eq!(answered(&ide.next()), 2);
    assert!(began.elapsed() < Duration::from_millis(1000));
    assert_eq!(answered(&ide.next()), 1);
    ide.finish();
}

#[test]
fn events_keep_their_order_beside_slow_requests() {
    let (mut ide, _) = start(APART);
    ide.ui(1, "slow", json!({ "ms": 1500 }));
    let topics: Vec<String> = (0..20).map(|n| format!("e{n}")).collect();
    for topic in &topics {
        ide.send(&RpcMessage::notification(
            "plugin/handleEvent",
            json!({ "topic": topic, "event": {} }),
        ));
    }
    let mut seen = Vec::new();
    for _ in &topics {
        let RpcMessage::Notification { params, .. } = ide.next() else {
            panic!("expected the events before the slow answer");
        };
        seen.push(params["data"].as_str().expect("topic").to_string());
    }
    assert_eq!(seen, topics);
    assert_eq!(answered(&ide.next()), 1);
    ide.finish();
}

#[test]
fn the_lifecycle_runs_alone() {
    let (mut ide, log) = start(APART);
    ide.send(&RpcMessage::request(1, "plugin/activate", json!({})));
    ide.ui(2, "first", json!({}));
    assert_eq!(answered(&ide.next()), 1);
    assert_eq!(answered(&ide.next()), 2);
    ide.ui(3, "busy", json!({ "ms": 300 }));
    ide.send(&RpcMessage::request(4, "plugin/deactivate", json!({})));
    assert_eq!(answered(&ide.next()), 3);
    assert_eq!(answered(&ide.next()), 4);
    ide.finish();
    assert_eq!(
        *log.lock().expect("log"),
        vec![
            "start activate",
            "end activate",
            "start first",
            "end first",
            "start busy",
            "end busy",
            "start deactivate",
            "end deactivate",
        ]
    );
}

#[test]
fn serial_lanes_take_one_job_at_a_time_in_order() {
    let (mut ide, log) = start(Lanes::SERIAL);
    ide.ui(1, "a", json!({ "ms": 100 }));
    ide.send(&RpcMessage::notification(
        "plugin/handleEvent",
        json!({ "topic": "between", "event": {} }),
    ));
    ide.ui(2, "b", json!({}));
    assert_eq!(answered(&ide.next()), 1);
    assert!(matches!(ide.next(), RpcMessage::Notification { .. }));
    assert_eq!(answered(&ide.next()), 2);
    ide.finish();
    assert_eq!(
        *log.lock().expect("log"),
        vec!["start a", "end a", "start b", "end b"]
    );
}

#[test]
fn many_requests_are_all_answered_by_few_threads() {
    let (mut ide, _) = start(APART);
    for id in 1..=500 {
        ide.ui(id, "n", json!({}));
    }
    let mut ids: Vec<i64> = (1..=500).map(|_| answered(&ide.next())).collect();
    ids.sort_unstable();
    assert_eq!(ids, (1..=500).collect::<Vec<_>>());
    ide.finish();
}

/// Asks the IDE on `ask`, and answers `inner` at once; counts the questions open at a time.
#[derive(Default)]
struct Asker {
    open: AtomicUsize,
    most: Arc<AtomicUsize>,
}

impl Plugin for Asker {
    fn ui_request(
        &self,
        cx: &Cx,
        _caller: &UiCaller,
        method: &str,
        _params: Value,
    ) -> Result<Value> {
        if method != "ask" {
            return Ok(json!(method));
        }
        let open = self.open.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(open, Ordering::SeqCst);
        let answer = cx.request("ide/question", json!(cx.id()));
        self.open.fetch_sub(1, Ordering::SeqCst);
        answer
    }
}

const ONE_THAT_GROWS: Lanes = Lanes {
    threads: 1,
    events_apart: true,
    grow: true,
};

/// The IDE's question to the plugin: its id and what it carries.
fn question(message: RpcMessage) -> (RpcId, Value) {
    match message {
        RpcMessage::Request { id, method, params } => {
            assert_eq!(method, "ide/question");
            (id, params)
        }
        other => panic!("expected the plugin's question, got {other:?}"),
    }
}

#[test]
fn a_call_back_into_the_plugin_runs_while_its_threads_wait_on_the_ide() {
    let mut ide = Ide::shared(Arc::new(Asker::default()), ONE_THAT_GROWS);
    ide.ui(1, "ask", json!({}));
    ide.ui(2, "ask", json!({}));
    let mut asked = vec![question(ide.next()), question(ide.next())];
    asked.sort_by_key(|(_, call)| call.as_i64());
    // Before answering, the IDE needs the plugin: every thread it had waits.
    ide.ui(3, "inner", json!({}));
    assert_eq!(
        ide.next(),
        RpcMessage::response(RpcId::Number(3), Ok(json!("inner")))
    );
    for (id, call) in asked {
        ide.send(&RpcMessage::response(id, Ok(json!({ "for": call }))));
    }
    let mut answers = vec![ide.next(), ide.next()];
    answers.sort_by_key(answered);
    assert_eq!(
        answers,
        vec![
            RpcMessage::response(RpcId::Number(1), Ok(json!({ "for": 1 }))),
            RpcMessage::response(RpcId::Number(2), Ok(json!({ "for": 2 }))),
        ]
    );
    ide.finish();
}

#[test]
fn threads_waiting_on_the_ide_stop_at_the_limit() {
    let plugin = Asker::default();
    let most = Arc::clone(&plugin.most);
    let mut ide = Ide::shared(Arc::new(plugin), ONE_THAT_GROWS);
    let calls = super::MAX_THREADS + 6;
    for id in 1..=calls {
        ide.ui(i64::try_from(id).expect("small"), "ask", json!({}));
    }
    let mut questions = VecDeque::new();
    let mut answers = 0;
    while answers < calls {
        // Questions are answered only once that many wait, so the limit is reached.
        if questions.len() >= super::MAX_THREADS.min(calls - answers)
            && let Some((id, call)) = questions.pop_front()
        {
            ide.send(&RpcMessage::response(id, Ok(call)));
        }
        match ide.next() {
            message @ RpcMessage::Request { .. } => questions.push_back(question(message)),
            message => {
                answered(&message);
                answers += 1;
            }
        }
    }
    assert_eq!(most.load(Ordering::SeqCst), super::MAX_THREADS);
    ide.finish();
}

#[test]
fn concurrent_lanes_fit_the_machine() {
    let lanes = Lanes::concurrent();
    assert!(lanes.events_apart && lanes.grow);
    if std::env::var_os("DEVFORGE_PLUGIN_THREADS").is_none() {
        assert!((4..=16).contains(&lanes.threads), "{lanes:?}");
    }
}
