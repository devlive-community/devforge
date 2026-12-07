use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_protocol::{Message, RequestId, Router, Session, decode};
use serde_json::{Value, json};

use super::{Bridge, Outbound, bulk_frame};

const WAIT: Duration = Duration::from_secs(5);

fn bridge(cancelled: Arc<AtomicBool>) -> Bridge {
    Bridge::new(Arc::new(move |_: &_| {
        let cancelled = Arc::clone(&cancelled);
        let mut router = Router::new();
        router
            .request("test/echo", |params, _| Ok(params))
            .expect("echo")
            .request("test/bulk", |_, context| {
                context.send_binary(vec![1, 2, 3])?;
                Ok(json!(3))
            })
            .expect("bulk")
            .request("test/slow", move |_, context| {
                let start = Instant::now();
                while !context.token.is_cancelled() && start.elapsed() < WAIT {
                    std::thread::sleep(Duration::from_millis(5));
                }
                cancelled.store(context.token.is_cancelled(), Ordering::SeqCst);
                Ok(Value::Null)
            })
            .expect("slow");
        (Session::new("test", "1.0.0", Vec::<String>::new()), router)
    }))
}

fn connect(bridge: &Bridge) -> Receiver<Outbound> {
    let (sender, receiver) = mpsc::channel();
    let sender = Mutex::new(sender);
    bridge
        .connect(move |outbound| sender.lock().expect("lock").send(outbound).is_ok())
        .expect("connect");
    receiver
}

fn request(id: u64, method: &str, params: Value) -> String {
    serde_json::to_string(&Message::request(id, method, params)).expect("encode")
}

fn next_json(receiver: &Receiver<Outbound>) -> Message {
    match receiver.recv_timeout(WAIT).expect("a frame") {
        Outbound::Json(text) => decode(&text).expect("valid message"),
        other => panic!("expected JSON, got {other:?}"),
    }
}

fn initialize(bridge: &Bridge, receiver: &Receiver<Outbound>) {
    bridge
        .send(&request(
            1,
            "session/initialize",
            json!({"protocolVersion": "1.0", "clientName": "test", "clientVersion": "0", "locale": "en"}),
        ))
        .expect("send");
    let (id, outcome) = next_json(receiver).into_outcome().expect("response");
    assert_eq!(id, RequestId(1));
    assert_eq!(outcome.expect("initialized")["sessionId"], "test");
}

#[test]
fn carries_requests_and_responses_as_json() {
    let bridge = bridge(Arc::default());
    let receiver = connect(&bridge);
    initialize(&bridge, &receiver);
    bridge
        .send(&request(2, "test/echo", json!({"text": "hi"})))
        .expect("send");
    assert_eq!(
        next_json(&receiver),
        Message::ok(RequestId(2), json!({"text": "hi"}))
    );
}

#[test]
fn bulk_data_carries_its_request_id() {
    assert_eq!(
        bulk_frame(RequestId(0x0102), &[9]),
        vec![0, 0, 0, 0, 0, 0, 1, 2, 9]
    );
    let bridge = bridge(Arc::default());
    let receiver = connect(&bridge);
    initialize(&bridge, &receiver);
    bridge
        .send(&request(7, "test/bulk", Value::Null))
        .expect("send");
    assert_eq!(
        receiver.recv_timeout(WAIT).expect("bulk"),
        Outbound::Bytes(bulk_frame(RequestId(7), &[1, 2, 3]))
    );
    assert_eq!(next_json(&receiver), Message::ok(RequestId(7), json!(3)));
}

#[test]
fn malformed_messages_and_missing_sessions_fail_at_once() {
    let bridge = bridge(Arc::default());
    assert_eq!(
        bridge
            .send(&request(1, "test/echo", Value::Null))
            .expect_err("not connected")
            .code(),
        "protocol.transport.closed"
    );
    let _receiver = connect(&bridge);
    assert_eq!(
        bridge.send("{").expect_err("malformed").code(),
        "protocol.malformed"
    );
    assert_eq!(
        bridge
            .send(&request(1, "no-namespace", Value::Null))
            .expect_err("bad method")
            .code(),
        "protocol.method.invalid"
    );
}

#[test]
fn reconnecting_starts_a_new_session_and_cancels_the_old_one() {
    let cancelled = Arc::new(AtomicBool::new(false));
    let bridge = bridge(Arc::clone(&cancelled));
    let first = connect(&bridge);
    initialize(&bridge, &first);
    bridge
        .send(&request(2, "test/slow", Value::Null))
        .expect("send");

    let second = connect(&bridge);
    // The new session needs its own handshake.
    bridge
        .send(&request(3, "test/echo", Value::Null))
        .expect("send");
    let (_, outcome) = next_json(&second).into_outcome().expect("response");
    assert_eq!(
        outcome.expect_err("not initialized").code(),
        "protocol.not-initialized"
    );
    initialize(&bridge, &second);

    let start = Instant::now();
    while !cancelled.load(Ordering::SeqCst) && start.elapsed() < WAIT {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        cancelled.load(Ordering::SeqCst),
        "the old request was cancelled"
    );
}

#[test]
fn a_closed_page_ends_delivery() {
    let bridge = bridge(Arc::default());
    let (sender, receiver) = mpsc::channel::<Outbound>();
    drop(receiver);
    bridge
        .connect(move |outbound| sender.send(outbound).is_ok())
        .expect("connect");
    // Sending still works; nothing reaches the page and nothing panics.
    bridge
        .send(&request(1, "test/echo", Value::Null))
        .expect("send");
    bridge.disconnect();
    assert!(bridge.send(&request(2, "test/echo", Value::Null)).is_err());
}
