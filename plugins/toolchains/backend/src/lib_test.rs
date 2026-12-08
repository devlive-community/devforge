use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use devforge_process_sdk::{RpcMessage, read_frame, serve_on, write_frame};
use serde_json::{Value, json};

use super::{CHANGED, ToolchainsPlugin};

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

/// Runs `calls` (UI requests: method and params) through the plugin's process protocol and
/// returns every message it sent back.
fn serve(plugin: ToolchainsPlugin, calls: &[(&str, Value)]) -> Vec<Value> {
    let mut input = Vec::new();
    for (index, (method, params)) in calls.iter().enumerate() {
        let request = RpcMessage::request(
            index as i64 + 1,
            "plugin/uiRequest",
            json!({ "caller": { "window": "main" }, "method": method, "params": params }),
        );
        write_frame(&mut input, &request.encode()).expect("frame");
    }
    let sink = Sink::default();
    serve_on(Cursor::new(input), sink.clone(), plugin).expect("served");
    let bytes = sink.0.lock().expect("sink").clone();
    let mut reader = Cursor::new(bytes);
    let mut out = Vec::new();
    while let Some(frame) = read_frame(&mut reader).expect("frame") {
        out.push(RpcMessage::decode(&frame).expect("message").to_json());
    }
    out
}

/// The answer to request `id`.
fn answer(messages: &[Value], id: i64) -> &Value {
    messages
        .iter()
        .find(|message| message["id"] == id)
        .unwrap_or_else(|| panic!("no answer to {id}: {messages:?}"))
}

#[test]
fn the_ui_adds_lists_finds_and_removes_toolchains() {
    let data = tempfile::tempdir().expect("data");
    let home = data.path().join("jdk-21");
    std::fs::create_dir(&home).expect("home");
    let toolchain = json!({
        "kind": "jdk", "vendor": "temurin", "version": "21.0.5+11", "arch": "any",
        "home": home, "source": { "type": "manual" },
        "executables": { "java": home.join("bin/java") }
    });
    let id = "jdk:temurin:21.0.5+11:any";
    let messages = serve(
        ToolchainsPlugin::with_data(Some(data.path().to_path_buf())),
        &[
            ("toolchains/add", json!({ "toolchain": toolchain })),
            ("toolchains/setDefault", json!({ "id": id })),
            ("toolchains/list", json!({})),
            (
                "toolchains/find",
                json!({ "requirement": { "kind": "jdk", "version": "21" } }),
            ),
            ("toolchains/remove", json!({ "id": id })),
            ("toolchains/get", json!({ "id": id })),
            (
                "toolchains/find",
                json!({ "requirement": { "kind": "jdk" } }),
            ),
        ],
    );
    assert_eq!(answer(&messages, 1)["result"]["id"], id);
    let listed = &answer(&messages, 3)["result"];
    assert_eq!(listed[0]["id"], id);
    assert_eq!(listed[0]["default"], true);
    assert_eq!(listed[0]["missing"], false);
    assert_eq!(answer(&messages, 4)["result"]["id"], id);
    assert_eq!(answer(&messages, 6)["result"], Value::Null);
    assert_eq!(answer(&messages, 7)["result"], Value::Null);
    assert!(data.path().join(super::DATABASE).is_file());

    // Adding, choosing the default and removing are each announced to the UI.
    let changes = messages
        .iter()
        .filter(|message| message["method"] == "ui/emit" && message["params"]["topic"] == CHANGED)
        .count();
    assert_eq!(changes, 3);
}

#[test]
fn bad_requests_come_back_as_error_codes() {
    let data = tempfile::tempdir().expect("data");
    let messages = serve(
        ToolchainsPlugin::with_data(Some(data.path().to_path_buf())),
        &[
            ("toolchains/get", json!({ "id": "not-an-id" })),
            ("toolchains/list", json!({ "kind": "Not A Kind" })),
            ("toolchains/remove", json!({ "id": "maven:-:3.9.9:any" })),
            ("toolchains/nothing", json!({})),
        ],
    );
    let code = |id: i64| answer(&messages, id)["error"]["data"]["code"].clone();
    assert_eq!(code(1), "toolchain.id-invalid");
    assert_eq!(code(2), "plugin.params.invalid");
    assert_eq!(code(3), "toolchain.unknown");
    assert_eq!(code(4), "plugin.ui-request.unsupported");
}

#[test]
fn without_a_data_folder_the_registry_is_unavailable() {
    let messages = serve(
        ToolchainsPlugin::with_data(None),
        &[("toolchains/list", json!({}))],
    );
    assert_eq!(
        answer(&messages, 1)["error"]["data"]["code"],
        "toolchains.no-data"
    );
}
