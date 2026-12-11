use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use devforge_process_sdk::{RpcMessage, read_frame, serve_serial_on, write_frame};
use serde_json::{Value, json};

use super::GradlePlugin;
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
fn call(plugin: GradlePlugin, implementation: &str, method: &str) -> Value {
    let mut input = Vec::new();
    let request = RpcMessage::request(
        1,
        "plugin/callExtension",
        json!({ "implementation": implementation, "method": method, "args": {} }),
    );
    write_frame(&mut input, &request.encode()).expect("frame");
    let sink = Sink::default();
    serve_serial_on(Cursor::new(input), sink.clone(), plugin).expect("served");
    let bytes = sink.0.lock().expect("sink").clone();
    let frame = read_frame(&mut Cursor::new(bytes))
        .expect("frame")
        .expect("an answer");
    RpcMessage::decode(&frame).expect("message").to_json()
}

#[test]
fn the_toolchains_plugin_gets_the_gradle_found() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path().join(".sdkman/candidates/gradle/8.10");
    std::fs::create_dir_all(home.join("bin")).expect("bin");
    std::fs::create_dir_all(home.join("lib")).expect("lib");
    std::fs::write(home.join("bin").join(crate::detect::GRADLE), "").expect("gradle");
    std::fs::write(home.join("lib/gradle-launcher-8.10.jar"), "").expect("core");
    let places = Places {
        home: Some(temp.path().to_path_buf()),
        ..Places::default()
    };
    let answer = call(GradlePlugin::with_places(places), "gradle", "detect");
    let found = &answer["result"]["toolchains"];
    assert_eq!(found.as_array().map(Vec::len), Some(1));
    assert_eq!(found[0]["kind"], "gradle");
    assert_eq!(found[0]["version"], "8.10");
    assert_eq!(found[0]["arch"], "any");
    assert_eq!(found[0]["source"]["how"], "sdkman");
}

#[test]
fn other_calls_are_refused() {
    let answer = call(
        GradlePlugin::with_places(Places::default()),
        "gradle",
        "install",
    );
    assert_eq!(
        answer["error"]["data"]["code"],
        "plugin.extension.unsupported"
    );
}
