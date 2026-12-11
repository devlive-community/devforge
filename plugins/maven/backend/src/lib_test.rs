use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use devforge_process_sdk::{RpcMessage, read_frame, serve_serial_on, write_frame};
use serde_json::{Value, json};

use super::MavenPlugin;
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
fn call(plugin: MavenPlugin, implementation: &str, method: &str) -> Value {
    let params = json!({ "implementation": implementation, "method": method, "args": {} });
    ask(plugin, "plugin/callExtension", params)
}

/// The answer to one request of the IDE.
fn ask(plugin: MavenPlugin, method: &str, params: Value) -> Value {
    let mut input = Vec::new();
    let request = RpcMessage::request(1, method, params);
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
fn the_toolchains_plugin_gets_the_maven_found() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path().join(".sdkman/candidates/maven/3.9.9");
    std::fs::create_dir_all(home.join("bin")).expect("bin");
    std::fs::create_dir_all(home.join("lib")).expect("lib");
    std::fs::write(home.join("bin").join(crate::detect::MVN), "").expect("mvn");
    std::fs::write(home.join("lib/maven-core-3.9.9.jar"), "").expect("core");
    let places = Places {
        home: Some(temp.path().to_path_buf()),
        ..Places::default()
    };
    let answer = call(MavenPlugin::with_places(places), "maven", "detect");
    let found = &answer["result"]["toolchains"];
    assert_eq!(found.as_array().map(Vec::len), Some(1));
    assert_eq!(found[0]["kind"], "maven");
    assert_eq!(found[0]["version"], "3.9.9");
    assert_eq!(found[0]["arch"], "any");
    assert_eq!(found[0]["source"]["how"], "sdkman");
}

#[test]
fn other_calls_are_refused() {
    let answer = call(
        MavenPlugin::with_places(Places::default()),
        "maven",
        "install",
    );
    assert_eq!(
        answer["error"]["data"]["code"],
        "plugin.extension.unsupported"
    );
}

#[test]
fn the_tool_window_sees_its_project() {
    let temp = tempfile::tempdir().expect("temp");
    std::fs::write(
        temp.path().join("pom.xml"),
        "<project><groupId>g</groupId><artifactId>app</artifactId><version>1</version></project>",
    )
    .expect("pom");
    let caller = json!({ "window": "project-1", "project": temp.path() });
    let answer = ask(
        MavenPlugin::new(),
        "plugin/uiRequest",
        json!({ "caller": caller, "method": "view", "params": null }),
    );
    let view = &answer["result"];
    assert_eq!(view["modules"][0]["artifactId"], "app", "{answer}");
    assert_eq!(view["resolved"], false);

    let empty = tempfile::tempdir().expect("temp");
    let caller = json!({ "window": "project-1", "project": empty.path() });
    let answer = ask(
        MavenPlugin::new(),
        "plugin/uiRequest",
        json!({ "caller": caller, "method": "view", "params": null }),
    );
    assert_eq!(answer["result"]["modules"], json!([]), "{answer}");

    let answer = ask(
        MavenPlugin::new(),
        "plugin/uiRequest",
        json!({ "caller": { "window": "welcome" }, "method": "view", "params": null }),
    );
    assert_eq!(answer["error"]["data"]["code"], "maven.no-project");
}
