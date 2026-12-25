use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_base::{Error, PluginId, Result};
use serde_json::{Value, json};

use crate::fixture::echo_plugin;
use crate::{HostHandler, LaunchSpec, NoHost, PROTOCOL_VERSION, ProcessPlugin};

fn plugin_id() -> PluginId {
    PluginId::parse("org.devlive.devforge.echo").expect("id")
}

fn spec() -> LaunchSpec {
    let program = echo_plugin().to_path_buf();
    let cwd = program.parent().expect("dir").to_path_buf();
    let mut spec = LaunchSpec::new(plugin_id(), program, cwd);
    spec.timeout = Duration::from_secs(10);
    spec.grace = Duration::from_secs(2);
    spec
}

fn launch(host: Arc<dyn HostHandler>) -> ProcessPlugin {
    ProcessPlugin::launch(&spec(), host).expect("launch")
}

#[derive(Default)]
struct RecordingHost {
    notifications: Mutex<Vec<(String, Value)>>,
}

impl HostHandler for RecordingHost {
    fn request(&self, plugin: &PluginId, method: &str, params: Value) -> Result<Value> {
        match method {
            "host/ping" if params == json!("fail") => {
                Err(Error::new("host.ping.refused").with("plugin", plugin.as_str()))
            }
            "host/ping" => Ok(json!({ "pong": params, "plugin": plugin.as_str() })),
            _ => Err(Error::new("process.rpc.method-not-found").with("method", method)),
        }
    }

    fn notification(&self, _plugin: &PluginId, method: &str, params: Value) {
        self.notifications
            .lock()
            .expect("lock")
            .push((method.to_string(), params));
    }
}

#[test]
fn initializes_and_calls_the_plugin() {
    let plugin = launch(Arc::new(NoHost));
    assert_eq!(plugin.info()["name"], json!("echo-plugin"));
    assert_eq!(
        plugin.info()["pluginId"],
        json!("org.devlive.devforge.echo")
    );
    assert_eq!(plugin.info()["protocolVersion"], json!(PROTOCOL_VERSION));

    plugin.activate().expect("activate");
    let big = "x".repeat(1 << 20);
    assert_eq!(
        plugin
            .handle_command("echo", &json!({ "big": big, "n": 1 }))
            .expect("echo"),
        json!({ "big": big, "n": 1 })
    );
    let unknown = plugin
        .handle_command("nope", &Value::Null)
        .expect_err("unknown");
    assert_eq!(unknown.code(), "echo.unknown-command");
    let called = plugin
        .call_extension("a", "b", &json!([1]))
        .expect("extension");
    assert_eq!(called["implementation"], "a");
    assert_eq!(called["method"], "b");
    assert_eq!(called["args"], json!([1]));
    let waited = plugin
        .call_extension_within("a", "c", &json!([2]), std::time::Duration::from_secs(600))
        .expect("extension within");
    assert_eq!(waited["method"], "c");

    assert_eq!(plugin.export_state().expect("export"), None);
    plugin
        .handle_event("test.topic", &json!({ "count": 2 }))
        .expect("event");
    assert_eq!(
        plugin.export_state().expect("export"),
        Some(json!({ "count": 2 }))
    );
    plugin.import_state(&json!({ "count": 5 })).expect("import");
    assert_eq!(
        plugin.export_state().expect("export"),
        Some(json!({ "count": 5 }))
    );

    plugin.deactivate().expect("deactivate");
    let status = plugin.shutdown().expect("status");
    assert!(status.success());
    assert!(!plugin.is_running());
    assert_eq!(
        plugin
            .handle_command("echo", &Value::Null)
            .expect_err("gone")
            .code(),
        "process.exited"
    );
}

#[test]
fn serves_the_plugins_calls_into_the_host() {
    let host = Arc::new(RecordingHost::default());
    let plugin = launch(Arc::clone(&host) as Arc<dyn HostHandler>);
    assert_eq!(
        plugin.handle_command("callHost", &json!(42)).expect("call"),
        json!({ "pong": 42, "plugin": "org.devlive.devforge.echo" })
    );
    let refused = plugin
        .handle_command("callHost", &json!("fail"))
        .expect("call");
    assert_eq!(refused["error"]["message"], json!("host.ping.refused"));
    assert_eq!(
        refused["error"]["data"]["params"]["plugin"],
        json!("org.devlive.devforge.echo")
    );

    plugin
        .handle_command("notifyHost", &json!({ "line": "hi" }))
        .expect("notify");
    assert_eq!(
        *host.notifications.lock().expect("lock"),
        [("host/log".to_string(), json!({ "line": "hi" }))]
    );
}

#[test]
fn passes_only_a_clean_environment() {
    let mut spec = spec();
    spec.env.push(("ECHO_MODE".into(), "loud".into()));
    // Set in the test process, so it would leak without the cleaning.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let plugin = ProcessPlugin::launch(&spec, Arc::new(NoHost)).expect("launch");
    let env = plugin.handle_command("env", &Value::Null).expect("env");
    assert_eq!(
        env["DEVFORGE_PLUGIN_ID"],
        json!("org.devlive.devforge.echo")
    );
    assert_eq!(env["ECHO_MODE"], json!("loud"));
    assert_eq!(env.get("CARGO_MANIFEST_DIR"), None);
}

#[test]
fn a_slow_call_times_out_and_the_plugin_stays_usable() {
    let plugin = launch(Arc::new(NoHost));
    let started = Instant::now();
    let error = plugin
        .request_within(
            Duration::from_millis(100),
            "plugin/handleCommand",
            json!({ "id": "sleep", "args": 500 }),
        )
        .expect_err("timeout");
    assert_eq!(error.code(), "process.request.timeout");
    assert!(started.elapsed() < Duration::from_millis(450));
    // The late answer to the abandoned request is dropped; the next call gets its own.
    assert_eq!(
        plugin.handle_command("echo", &json!(1)).expect("echo"),
        json!(1)
    );
}

#[test]
fn a_window_waits_longer_than_other_callers() {
    let mut spec = spec();
    // Also the time the process has to start, on a busy machine too.
    spec.timeout = Duration::from_secs(8);
    let plugin = ProcessPlugin::launch(&spec, Arc::new(NoHost)).expect("launch");
    let caller = json!({ "window": "w" });
    plugin
        .ui_request(&caller, "sleep", &json!(8300))
        .expect("answered after the usual limit");
}

#[test]
fn a_crash_fails_waiting_calls_and_keeps_stderr() {
    let plugin = launch(Arc::new(NoHost));
    plugin
        .handle_command("stderr", &json!("about to crash"))
        .expect("stderr");
    let error = plugin
        .handle_command("crash", &Value::Null)
        .expect_err("crash");
    assert_eq!(error.code(), "process.exited");

    let deadline = Instant::now() + Duration::from_secs(5);
    while plugin.is_running() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(plugin.exit_status().and_then(|s| s.code()), Some(3));
    while plugin.recent_stderr().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(plugin.recent_stderr(), ["about to crash"]);
}

#[test]
fn a_plugin_breaking_the_protocol_is_cut_off() {
    let plugin = launch(Arc::new(NoHost));
    let error = plugin
        .handle_command("garbage", &Value::Null)
        .expect_err("garbage");
    assert_eq!(error.code(), "process.exited");
    assert_eq!(
        error.cause().map(Error::code),
        Some("process.frame.malformed")
    );
    // It cannot be talked to any more; shutting it down still ends the process.
    assert!(plugin.shutdown().is_some());
    assert!(!plugin.is_running());
}

#[test]
fn a_plugin_ignoring_shutdown_is_killed() {
    let mut spec = spec();
    spec.grace = Duration::from_millis(300);
    let plugin = ProcessPlugin::launch(&spec, Arc::new(NoHost)).expect("launch");
    plugin
        .handle_command("stubborn", &Value::Null)
        .expect_err("unknown command, but now stubborn");
    let started = Instant::now();
    let status = plugin.shutdown().expect("killed");
    assert!(!status.success());
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn launch_failures_are_reported() {
    let mut spec = spec();
    spec.program = spec.cwd.join("does-not-exist");
    assert_eq!(
        ProcessPlugin::launch(&spec, Arc::new(NoHost))
            .expect_err("missing")
            .code(),
        "process.spawn.failed"
    );
}
