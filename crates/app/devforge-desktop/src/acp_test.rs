use std::io::{BufRead, Write};

use serde_json::{Value, json};

use super::lines_of;

#[test]
fn lines_are_taken_from_a_line_on() {
    let text = "a\nb\nc\n";
    assert_eq!(lines_of(text, None, None), text);
    assert_eq!(lines_of(text, Some(2), None), "b\nc\n");
    assert_eq!(lines_of(text, Some(2), Some(1)), "b\n");
    assert_eq!(lines_of(text, Some(9), None), "");
}

fn send(message: &Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{message}").expect("write");
    out.flush().expect("flush");
}

/// Sends request `method` and waits for its answer.
fn ask(
    lines: &mut impl Iterator<Item = std::io::Result<String>>,
    id: u64,
    method: &str,
    params: Value,
) -> Value {
    send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
    loop {
        let line = lines.next().expect("answer").expect("line");
        let message: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        if message["id"] == id && message.get("method").is_none() {
            return message;
        }
    }
}

/// Not a test of its own: the agent `ai_acp`'s tests start, this test program run again with
/// `DEVFORGE_ACP_FAKE` set. In its turn it says something, reads `a.txt`, asks to write, and
/// when allowed writes what it read to `b.txt`, then tries `.devforge/ai.toml`.
#[test]
fn fake_agent() {
    if std::env::var_os("DEVFORGE_ACP_FAKE").is_none() {
        return;
    }
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    // The test harness began a line of its own.
    send(&Value::Null);
    let mut cwd = String::new();
    while let Some(Ok(line)) = lines.next() {
        let message: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        let id = message["id"].clone();
        let result = match message["method"].as_str() {
            Some("initialize") => {
                json!({ "protocolVersion": 1, "agentInfo": { "name": "fake", "version": "1" } })
            }
            Some("session/new") => {
                cwd = message["params"]["cwd"].as_str().unwrap_or("").to_string();
                json!({ "sessionId": "s1", "configOptions": [{
                    "id": "llm", "category": "model", "currentValue": "a",
                    "options": [{ "value": "a", "name": "A" }, { "value": "b", "name": "B" }] }] })
            }
            Some("session/set_config_option") => {
                assert_eq!(message["params"]["configId"], "llm");
                json!({ "configOptions": [] })
            }
            Some("session/prompt") => {
                send(
                    &json!({ "jsonrpc": "2.0", "method": "session/update", "params": {
                    "sessionId": "s1",
                    "update": { "sessionUpdate": "agent_message_chunk",
                                "content": { "type": "text", "text": "working" } } } }),
                );
                let read = ask(
                    &mut lines,
                    100,
                    "fs/read_text_file",
                    json!({ "sessionId": "s1", "path": format!("{cwd}/a.txt") }),
                );
                let text = read["result"]["content"].as_str().unwrap_or("").to_string();
                let allowed = ask(
                    &mut lines,
                    101,
                    "session/request_permission",
                    json!({
                    "sessionId": "s1",
                    "toolCall": { "toolCallId": "t1", "title": "Write b.txt", "kind": "edit" },
                    "options": [{ "optionId": "allow", "name": "Allow", "kind": "allow_once" },
                                { "optionId": "reject", "name": "Reject", "kind": "reject_once" }] }),
                );
                if allowed["result"]["outcome"]["optionId"] == "allow" {
                    ask(
                        &mut lines,
                        102,
                        "fs/write_text_file",
                        json!({ "sessionId": "s1",
                        "path": format!("{cwd}/b.txt"), "content": format!("{text}!") }),
                    );
                }
                let protected = ask(
                    &mut lines,
                    103,
                    "fs/write_text_file",
                    json!({
                    "sessionId": "s1", "path": format!("{cwd}/.devforge/ai.toml"), "content": "" }),
                );
                let stop = if protected.get("error").is_some() {
                    "end_turn"
                } else {
                    "refusal"
                };
                json!({ "stopReason": stop })
            }
            _ => continue,
        };
        send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }
    std::process::exit(0);
}
