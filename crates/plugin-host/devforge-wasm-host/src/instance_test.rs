use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_base::{ParamValue, PluginId};
use serde_json::{Value, json};

use crate::fixture::hello_plugin;
use crate::{Budget, Capabilities, HostApi, Limits, LogLevel, WasmEngine, WasmPlugin};

#[derive(Default)]
struct Recorder {
    logs: Mutex<Vec<String>>,
}

impl HostApi for Recorder {
    fn log(&self, plugin: &PluginId, _level: LogLevel, message: &str) {
        self.logs
            .lock()
            .expect("lock")
            .push(format!("{plugin}: {message}"));
    }

    fn setting(&self, _plugin: &PluginId, key: &str) -> Option<Value> {
        (key == "hello.greeting").then(|| json!("hi"))
    }
}

fn plugin_id() -> PluginId {
    PluginId::parse("org.devlive.devforge.hello").expect("id")
}

#[test]
fn runs_a_plugin_component() {
    let engine = WasmEngine::new().expect("engine");
    let component = engine.compile(hello_plugin()).expect("compile");
    let api = Arc::new(Recorder::default());
    let plugin = engine
        .instantiate(
            plugin_id(),
            &component,
            Arc::clone(&api) as Arc<dyn HostApi>,
            Limits::default(),
            Capabilities::none(),
        )
        .expect("instantiate");

    plugin.activate().expect("activate");
    assert_eq!(
        *api.logs.lock().expect("lock"),
        ["org.devlive.devforge.hello: hello plugin activated"]
    );
    assert_eq!(
        plugin
            .handle_command("hello.echo", &json!({ "n": 1 }))
            .expect("echo"),
        json!({ "echo": { "n": 1 } })
    );
    assert_eq!(
        plugin
            .handle_command("hello.setting", &Value::Null)
            .expect("setting"),
        json!("hi")
    );
    let unknown = plugin
        .handle_command("hello.nope", &Value::Null)
        .expect_err("unknown");
    assert_eq!(unknown.code(), "hello.unknown-command");

    plugin
        .handle_event("test.topic", &json!({}))
        .expect("event");
    assert_eq!(
        plugin
            .handle_command("hello.events", &Value::Null)
            .expect("events"),
        json!(1)
    );

    for expected in 1..=3 {
        assert_eq!(
            plugin
                .call_extension("counter", "increment", &Value::Null)
                .expect("call"),
            json!(expected)
        );
    }

    // State moves to a fresh instance, as during a hot update.
    let state = plugin.export_state().expect("export").expect("state");
    plugin.deactivate().expect("deactivate");
    let next = engine
        .instantiate(
            plugin_id(),
            &component,
            Arc::clone(&api) as Arc<dyn HostApi>,
            Limits::default(),
            Capabilities::none(),
        )
        .expect("instantiate");
    next.import_state(&state).expect("import");
    assert_eq!(
        next.call_extension("counter", "increment", &Value::Null)
            .expect("call"),
        json!(4)
    );
}

#[test]
fn a_trap_poisons_only_its_instance() {
    let engine = WasmEngine::new().expect("engine");
    let component = engine.compile(hello_plugin()).expect("compile");
    let plugin = engine
        .instantiate(
            plugin_id(),
            &component,
            Arc::new(crate::Unsupported),
            Limits::default(),
            Capabilities::none(),
        )
        .expect("instantiate");
    let trap = plugin
        .handle_command("hello.trap", &Value::Null)
        .expect_err("trap");
    assert_eq!(trap.code(), "wasm.trap");
    assert!(plugin.is_poisoned());
    assert_eq!(
        plugin.activate().expect_err("poisoned").code(),
        "wasm.instance.poisoned"
    );

    let fresh = engine
        .instantiate(
            plugin_id(),
            &component,
            Arc::new(crate::Unsupported),
            Limits::default(),
            Capabilities::none(),
        )
        .expect("instantiate");
    fresh.activate().expect("activate");
    match engine.compile(b"not wasm") {
        Err(error) => assert_eq!(error.code(), "wasm.component.invalid"),
        Ok(_) => panic!("accepted invalid bytes"),
    }
}

fn limited(engine: &WasmEngine, limits: Limits) -> WasmPlugin {
    let component = engine.compile(hello_plugin()).expect("compile");
    engine
        .instantiate(
            plugin_id(),
            &component,
            Arc::new(crate::Unsupported),
            limits,
            Capabilities::none(),
        )
        .expect("instantiate")
}

#[test]
fn a_call_past_its_deadline_is_interrupted() {
    let engine = WasmEngine::new().expect("engine");
    let plugin = limited(
        &engine,
        Limits {
            call: Budget {
                deadline: Duration::from_millis(50),
                fuel: None,
            },
            ..Limits::default()
        },
    );
    let started = Instant::now();
    let error = plugin
        .handle_command("hello.spin", &Value::Null)
        .expect_err("deadline");
    assert_eq!(error.code(), "wasm.limit.deadline");
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(plugin.violations(), 1);
    assert!(plugin.is_poisoned());
}

#[test]
fn an_interactive_budget_overrides_the_default() {
    let engine = WasmEngine::new().expect("engine");
    let plugin = limited(&engine, Limits::default());
    assert_eq!(
        plugin
            .call_extension_within(Budget::INTERACTIVE, "counter", "increment", &Value::Null)
            .expect("fast call"),
        json!(1)
    );
    assert_eq!(plugin.violations(), 0);
}

#[test]
fn a_call_out_of_fuel_is_stopped() {
    let engine = WasmEngine::new().expect("engine");
    let plugin = limited(
        &engine,
        Limits {
            call: Budget {
                deadline: Duration::from_secs(30),
                fuel: Some(5_000_000),
            },
            ..Limits::default()
        },
    );
    // Ordinary calls fit in the budget, and every call gets a fresh one.
    for _ in 0..3 {
        plugin
            .handle_command("hello.echo", &json!(1))
            .expect("echo");
    }
    let error = plugin
        .handle_command("hello.spin", &Value::Null)
        .expect_err("fuel");
    assert_eq!(error.code(), "wasm.limit.fuel");
    assert_eq!(plugin.violations(), 1);
}

#[test]
fn memory_growth_past_the_limit_traps() {
    let engine = WasmEngine::new().expect("engine");
    let plugin = limited(
        &engine,
        Limits {
            memory_bytes: 32 << 20,
            ..Limits::default()
        },
    );
    plugin.activate().expect("activate");
    let error = plugin
        .handle_command("hello.grow", &Value::Null)
        .expect_err("memory");
    assert_eq!(error.code(), "wasm.limit.memory");
    assert!(
        error
            .params()
            .iter()
            .any(|(name, value)| name == "limit" && *value == ParamValue::from(32_usize << 20))
    );
    assert_eq!(plugin.violations(), 1);

    // Other instances keep their own budget.
    let other = limited(&engine, Limits::default());
    other.activate().expect("activate");
}

#[test]
fn instantiation_respects_the_memory_limit() {
    let engine = WasmEngine::new().expect("engine");
    let component = engine.compile(hello_plugin()).expect("compile");
    let error = engine
        .instantiate(
            plugin_id(),
            &component,
            Arc::new(crate::Unsupported),
            Limits {
                memory_bytes: 1024,
                ..Limits::default()
            },
            Capabilities::none(),
        )
        .expect_err("too small");
    assert_eq!(error.code(), "wasm.limit.memory");
}
