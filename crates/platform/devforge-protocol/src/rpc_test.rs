use std::sync::mpsc;
use std::time::Duration;

use devforge_base::{CancellationToken, Error};
use serde_json::{Value, json};

use super::{Client, Router, serve};
use crate::{INITIALIZE, Message, Session, in_proc_pair};

fn hello() -> Value {
    json!({
        "protocolVersion": "1.0",
        "clientName": "test",
        "clientVersion": "0",
        "locale": "en",
        "capabilities": ["streams"],
    })
}

fn start(router: Router) -> (Client, mpsc::Receiver<Message>) {
    let (client_end, server_end) = in_proc_pair();
    serve(
        server_end,
        Session::new("s", "0", ["streams".to_string()]),
        router,
    );
    let (push_tx, push_rx) = mpsc::channel();
    let client = Client::new(
        client_end,
        Box::new(move |message| {
            let _ = push_tx.send(message);
        }),
    );
    (client, push_rx)
}

#[test]
fn handshakes_then_routes_requests_streams_and_notifications() {
    let (seen_tx, seen_rx) = mpsc::channel();
    let mut router = Router::new();
    router
        .request("math/sum", |params, _| {
            let numbers: Vec<i64> =
                serde_json::from_value(params).map_err(|_| Error::new("math.bad-input"))?;
            Ok(json!(numbers.iter().sum::<i64>()))
        })
        .expect("route")
        .request("search/run", |_, ctx| {
            ctx.stream(0, json!(["A.java"]), false)?;
            ctx.stream(1, json!(["B.java"]), true)?;
            Ok(json!({ "total": 2 }))
        })
        .expect("route")
        .notification("editor/didChange", move |params| {
            let _ = seen_tx.send(params);
        })
        .expect("route");
    let (client, pushes) = start(router);

    assert_eq!(
        client
            .request("math/sum", json!([1]), None)
            .expect_err("early")
            .code(),
        "protocol.not-initialized"
    );
    let server = client
        .request(INITIALIZE, hello(), None)
        .expect("initialize");
    assert_eq!(server["capabilities"], json!(["streams"]));

    assert_eq!(
        client
            .request("math/sum", json!([1, 2, 3]), None)
            .expect("sum"),
        json!(6)
    );
    assert_eq!(
        client
            .request("math/sum", json!("x"), None)
            .expect_err("bad")
            .code(),
        "math.bad-input"
    );
    assert_eq!(
        client
            .request("math/divide", json!(null), None)
            .expect_err("missing")
            .code(),
        "protocol.method.not-found"
    );

    assert_eq!(
        client
            .request("search/run", Value::Null, None)
            .expect("search"),
        json!({ "total": 2 })
    );
    let chunks: Vec<_> = pushes.try_iter().collect();
    assert_eq!(chunks.len(), 2);
    assert!(matches!(
        &chunks[1],
        Message::Stream {
            seq: 1,
            done: true,
            ..
        }
    ));

    client
        .notify("editor/didChange", json!({ "version": 2 }))
        .expect("notify");
    assert_eq!(
        seen_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("notification"),
        json!({ "version": 2 })
    );
}

#[test]
fn cancels_running_requests_and_contains_panics() {
    let mut router = Router::new();
    router
        .request("index/rebuild", |_, ctx| {
            while !ctx.token.is_cancelled() {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(Error::cancelled())
        })
        .expect("route")
        .request("bug/panic", |_, _| panic!("handler bug"))
        .expect("route");
    let (client, _pushes) = start(router);
    client
        .request(INITIALIZE, hello(), None)
        .expect("initialize");

    let token = CancellationToken::new();
    let canceller = token.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        canceller.cancel();
    });
    let error = client
        .request("index/rebuild", Value::Null, Some(&token))
        .expect_err("cancelled");
    assert_eq!(error.code(), Error::cancelled().code());

    assert_eq!(
        client
            .request("bug/panic", Value::Null, None)
            .expect_err("panic")
            .code(),
        "protocol.handler.panicked"
    );
}

#[test]
fn router_rejects_bad_and_duplicate_methods() {
    let mut router = Router::new();
    router
        .request("a/b", |_, _| Ok(Value::Null))
        .expect("route");
    assert_eq!(
        router
            .request("a/b", |_, _| Ok(Value::Null))
            .expect_err("dup")
            .code(),
        "protocol.method.duplicate"
    );
    assert_eq!(
        router
            .request(INITIALIZE, |_, _| Ok(Value::Null))
            .expect_err("reserved")
            .code(),
        "protocol.method.duplicate"
    );
    assert_eq!(
        router
            .notification("nope", |_| {})
            .expect_err("invalid")
            .code(),
        "protocol.method.invalid"
    );
}
