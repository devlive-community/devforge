use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use devforge_process_sdk::{RpcMessage, read_frame, serve_on, write_frame};
use serde_json::{Value, json};

use super::JvmPlugin;
use crate::detect::Places;

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("sink").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The answer to one `plugin/callExtension`.
fn call(plugin: JvmPlugin, implementation: &str, method: &str) -> Value {
    let mut input = Vec::new();
    let request = RpcMessage::request(
        1,
        "plugin/callExtension",
        json!({ "implementation": implementation, "method": method, "args": {} }),
    );
    write_frame(&mut input, &request.encode()).expect("frame");
    let sink = Sink::default();
    serve_on(Cursor::new(input), sink.clone(), plugin).expect("served");
    let bytes = sink.0.lock().expect("sink").clone();
    let frame = read_frame(&mut Cursor::new(bytes))
        .expect("frame")
        .expect("an answer");
    RpcMessage::decode(&frame).expect("message").to_json()
}

#[test]
fn the_toolchains_plugin_gets_the_jdks_found() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path().join(".jdks/temurin-21");
    std::fs::create_dir_all(home.join("bin")).expect("bin");
    std::fs::write(
        home.join("release"),
        "IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_RUNTIME_VERSION=\"21.0.5+11-LTS\"\nOS_ARCH=\"aarch64\"\n",
    )
    .expect("release");
    let exe = std::env::consts::EXE_SUFFIX;
    std::fs::write(home.join("bin").join(format!("javac{exe}")), "").expect("javac");
    let places = Places {
        home: Some(temp.path().to_path_buf()),
        ..Places::default()
    };
    let answer = call(JvmPlugin::with_places(places), "jdk", "detect");
    let found = &answer["result"]["toolchains"];
    assert_eq!(found.as_array().map(Vec::len), Some(1));
    assert_eq!(found[0]["kind"], "jdk");
    assert_eq!(found[0]["vendor"], "temurin");
    assert_eq!(found[0]["version"], "21.0.5+11");
    assert_eq!(found[0]["arch"], "aarch64");
    assert_eq!(found[0]["source"]["how"], "jdks");
}

#[test]
fn other_calls_are_refused() {
    let answer = call(JvmPlugin::with_places(Places::default()), "jdk", "install");
    assert_eq!(
        answer["error"]["data"]["code"],
        "plugin.extension.unsupported"
    );
}

/// The answer to one `plugin/callService` of the launcher.
fn call_service(plugin: JvmPlugin, method: &str, args: Value) -> Value {
    let mut input = Vec::new();
    let request = RpcMessage::request(
        1,
        "plugin/callService",
        json!({ "implementation": super::LAUNCHER, "method": method, "args": args,
                "caller": { "plugin": "com.example.sample", "dir": "/plugins/sample" } }),
    );
    write_frame(&mut input, &request.encode()).expect("frame");
    let sink = Sink::default();
    serve_on(Cursor::new(input), sink.clone(), plugin).expect("served");
    let bytes = sink.0.lock().expect("sink").clone();
    let frame = read_frame(&mut Cursor::new(bytes))
        .expect("frame")
        .expect("an answer");
    RpcMessage::decode(&frame).expect("message").to_json()
}

#[test]
fn the_launcher_service_offers_the_forms_choices() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path().join(".jdks/temurin-21");
    std::fs::create_dir_all(home.join("bin")).expect("bin");
    std::fs::write(
        home.join("release"),
        "JAVA_RUNTIME_VERSION=\"21.0.5+11-LTS\"\n",
    )
    .expect("release");
    let exe = std::env::consts::EXE_SUFFIX;
    std::fs::write(home.join("bin").join(format!("javac{exe}")), "").expect("javac");
    let places = Places {
        home: Some(temp.path().to_path_buf()),
        ..Places::default()
    };
    let answer = call_service(
        JvmPlugin::with_places(places),
        "choices",
        json!({ "project": temp.path(), "key": "jdk" }),
    );
    assert_eq!(
        answer["result"]["choices"].as_array().map(Vec::len),
        Some(1)
    );
    let answer = call_service(JvmPlugin::default(), "install", json!({}));
    assert_eq!(
        answer["error"]["data"]["code"],
        "plugin.service.unsupported"
    );
    let answer = call_service(JvmPlugin::default(), "launch", json!({ "options": {} }));
    assert_eq!(answer["error"]["data"]["code"], "plugin.params.invalid");
}

#[test]
fn the_launcher_service_tells_what_a_source_runs() {
    let source = json!({ "path": "/p/App.java", "text": "package a;\nclass App {\n  static void main(String[] args) {}\n}\n" });
    let answer = call_service(JvmPlugin::default(), "places", source.clone());
    let line = |line: u32| json!({ "line": line, "name": "App" });
    assert_eq!(answer["result"]["places"], json!([line(1), line(2)]));
    let answer = call_service(JvmPlugin::default(), "produce", source);
    assert_eq!(
        answer["result"],
        json!({ "name": "App", "options": { "mainClass": "a.App" } })
    );
}
