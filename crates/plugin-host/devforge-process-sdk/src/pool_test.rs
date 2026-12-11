use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_base::Result;
use serde_json::{Value, json};

use super::Lanes;
use crate::context::Cx;
use crate::jsonrpc::{RpcId, RpcMessage};
use crate::serve::UiCaller;
use crate::serve::tests::Ide;
use crate::shared::SharedPlugin;

const APART: Lanes = Lanes {
    threads: 4,
    events_apart: true,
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

impl SharedPlugin for Sleeper {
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
