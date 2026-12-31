use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use devforge_process_sdk::{RpcMessage, read_frame, serve_on, write_frame};
use serde_json::{Value, json};

use super::ProjectViewPlugin;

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

/// The plugin's answers, as JSON-RPC messages, to `requests`.
fn serve(requests: &[RpcMessage]) -> Vec<Value> {
    let mut input = Vec::new();
    for request in requests {
        write_frame(&mut input, &request.encode()).expect("frame");
    }
    let sink = Sink::default();
    serve_on(Cursor::new(input), sink.clone(), ProjectViewPlugin::new()).expect("served");
    let bytes = sink.0.lock().expect("sink").clone();
    let mut reader = Cursor::new(bytes);
    let mut out = Vec::new();
    while let Some(frame) = read_frame(&mut reader).expect("frame") {
        out.push(RpcMessage::decode(&frame).expect("message").to_json());
    }
    out
}

fn page(id: i64, caller: Value, provider: &str, parent: Option<&Path>) -> RpcMessage {
    RpcMessage::request(
        id,
        "plugin/viewPage",
        json!({ "caller": caller, "provider": provider, "request": { "query": "", "parent": parent } }),
    )
}

#[test]
fn lists_the_project_of_the_calling_window() {
    let temp = tempfile::tempdir().expect("temp");
    fs::create_dir_all(temp.path().join("src")).expect("dir");
    fs::write(temp.path().join("src/App.java"), "x").expect("file");
    fs::write(temp.path().join("README.md"), "x").expect("file");
    let project = json!({ "window": "w1", "project": temp.path() });

    let answers = serve(&[
        page(1, project.clone(), "files", None),
        page(2, json!({ "window": "welcome" }), "files", None),
        page(3, project.clone(), "other", None),
        page(4, project, "files", Some(temp.path())),
    ]);
    let result = |id: i64| {
        answers
            .iter()
            // What the plugin asks the IDE has ids of its own.
            .find(|a| a["id"] == id && a.get("method").is_none())
            .unwrap_or_else(|| panic!("answer {id}"))
            .clone()
    };

    // The project's folder, which is open; its files are in it.
    let top = result(1)["result"].clone();
    assert_eq!(top["total"], 1);
    assert_eq!(top["items"][0]["path"], json!(temp.path()));
    assert_eq!(top["items"][0]["open"], true);
    let listed = result(4)["result"].clone();
    assert_eq!(listed["total"], 2);
    assert_eq!(listed["items"][0]["name"], "src");
    assert_eq!(listed["items"][0]["hasChildren"], true);
    assert_eq!(listed["items"][1]["name"], "README.md");
    assert_eq!(result(2)["error"]["data"]["code"], "files.no-project");
    assert_eq!(
        result(3)["error"]["data"]["code"],
        "plugin.view-provider.unsupported"
    );
}
