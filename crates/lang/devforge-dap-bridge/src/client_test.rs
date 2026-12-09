use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::{AdapterCommand, AdapterEvents, AdapterOptions, Connection, DebugAdapter};
use crate::fixture::fake_adapter;

struct Quiet;
impl AdapterEvents for Quiet {}

fn spawned() -> AdapterOptions {
    AdapterOptions {
        name: "fake".into(),
        connection: Connection::Spawn(AdapterCommand {
            program: fake_adapter().to_path_buf(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: std::env::temp_dir(),
        }),
        adapter_id: "fake".into(),
        start_timeout: Duration::from_secs(30),
    }
}

#[test]
fn an_adapter_is_initialized_and_asked() {
    let adapter = DebugAdapter::start(&spawned(), Arc::new(Quiet)).expect("start");
    assert!(adapter.supports("supportsConfigurationDoneRequest"));
    assert!(!adapter.supports("supportsStepBack"));
    let threads = adapter
        .request("threads", serde_json::Value::Null, Duration::from_secs(5))
        .expect("threads");
    assert_eq!(threads["threads"][0]["name"], "main");
    let error = adapter
        .request(
            "evaluate",
            json!({ "expression": "boom" }),
            Duration::from_secs(5),
        )
        .expect_err("refused");
    assert_eq!(error.code(), "dap.request-failed");
    assert_eq!(error.params()["message"], "refused".into());
    let error = adapter
        .request("launch", json!({ "fail": true }), Duration::from_secs(5))
        .expect_err("refused");
    assert_eq!(error.params()["message"], "cannot launch it".into());
    adapter.close();
    assert!(!adapter.is_connected());
    assert_eq!(
        adapter
            .request("threads", serde_json::Value::Null, Duration::from_secs(1))
            .expect_err("closed")
            .code(),
        "dap.exited"
    );
}

#[test]
fn a_listening_adapter_is_reached_on_its_port() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("bind")
        .local_addr()
        .expect("address")
        .port();
    let mut child = std::process::Command::new(fake_adapter())
        .args(["--listen", &port.to_string()])
        .spawn()
        .expect("listen");
    let options = AdapterOptions {
        connection: Connection::Connect {
            host: "127.0.0.1".into(),
            port,
        },
        ..spawned()
    };
    let adapter = DebugAdapter::start(&options, Arc::new(Quiet)).expect("connect");
    assert!(adapter.supports("supportsTerminateRequest"));
    adapter.close();
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn an_adapter_that_is_not_there_fails_to_start() {
    let options = AdapterOptions {
        connection: Connection::Connect {
            host: "127.0.0.1".into(),
            port: 1,
        },
        start_timeout: Duration::from_millis(300),
        ..spawned()
    };
    let error = DebugAdapter::start(&options, Arc::new(Quiet)).expect_err("nobody");
    assert_eq!(error.code(), "dap.connect-failed");
    let options = AdapterOptions {
        connection: Connection::Spawn(AdapterCommand {
            program: "/no/such/adapter".into(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: std::env::temp_dir(),
        }),
        ..spawned()
    };
    let error = DebugAdapter::start(&options, Arc::new(Quiet)).expect_err("no program");
    assert_eq!(error.code(), "dap.spawn-failed");
}
