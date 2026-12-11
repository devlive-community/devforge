use std::io::BufReader;

use devforge_process_sdk::{RpcMessage, read_frame, serve_on, write_frame};
use serde_json::{Value, json};

use super::Backend;

/// The answers to `requests`, served as the IDE would.
fn answers(requests: &[RpcMessage]) -> Vec<Value> {
    let (input, mut to_plugin) = std::io::pipe().expect("pipe");
    let (from_plugin, output) = std::io::pipe().expect("pipe");
    let served =
        std::thread::spawn(move || serve_on(BufReader::new(input), output, Backend::default()));
    let mut from_plugin = BufReader::new(from_plugin);
    let mut out = Vec::new();
    for request in requests {
        write_frame(&mut to_plugin, &request.encode()).expect("send");
        let frame = read_frame(&mut from_plugin)
            .expect("read")
            .expect("an answer");
        out.push(RpcMessage::decode(&frame).expect("message").to_json());
    }
    drop(to_plugin);
    served.join().expect("join").expect("served");
    out
}

fn ui(id: i64, method: &str, params: Value) -> RpcMessage {
    let params = json!({ "caller": { "window": "w" }, "method": method, "params": params });
    RpcMessage::request(id, "plugin/uiRequest", params)
}

#[test]
fn greets_and_counts() {
    let answers = answers(&[
        ui(1, "greet", json!({ "name": "Ada" })),
        ui(2, "greet", json!({})),
        ui(3, "wave", json!({})),
    ]);
    assert_eq!(
        answers[0]["result"],
        json!({ "text": "Hello, Ada!", "count": 1, "window": "w" })
    );
    assert_eq!(answers[1]["result"]["count"], 2);
    assert_eq!(
        answers[2]["error"]["data"]["code"],
        "plugin.ui-request.unsupported"
    );
}
