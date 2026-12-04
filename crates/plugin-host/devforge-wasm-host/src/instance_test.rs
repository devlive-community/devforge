use std::sync::{Arc, Mutex};

use devforge_base::PluginId;
use serde_json::{Value, json};

use crate::fixture::hello_plugin;
use crate::{HostApi, LogLevel, WasmEngine};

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
        .instantiate(plugin_id(), &component, Arc::new(crate::Unsupported))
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
        .instantiate(plugin_id(), &component, Arc::new(crate::Unsupported))
        .expect("instantiate");
    fresh.activate().expect("activate");
    match engine.compile(b"not wasm") {
        Err(error) => assert_eq!(error.code(), "wasm.component.invalid"),
        Ok(_) => panic!("accepted invalid bytes"),
    }
}
