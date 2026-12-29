use std::sync::Mutex;
use std::time::Duration;

use devforge_base::{CancellationToken, Result};
use serde_json::{Value, json};

use super::{Answered, Client, Http, Post, Transport, answer_in, result_text};

/// A server answering by method, keeping what it was sent.
#[derive(Default)]
struct Scripted {
    sent: Mutex<Vec<Value>>,
}

impl Transport for Scripted {
    fn request(
        &self,
        id: u64,
        message: &Value,
        _timeout: Duration,
        _token: &CancellationToken,
    ) -> Result<Value> {
        self.sent.lock().expect("sent").push(message.clone());
        let result = match message["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": "2025-06-18",
                "serverInfo": { "name": "files", "version": "1.2" },
                "capabilities": { "tools": {} }
            }),
            Some("tools/list") if message["params"]["cursor"].is_null() => json!({
                "tools": [{ "name": "read", "description": "Reads.", "inputSchema": { "type": "object" } }],
                "nextCursor": "2"
            }),
            Some("tools/list") => json!({ "tools": [{ "name": "write" }] }),
            Some("tools/call") if message["params"]["name"] == "fail" => {
                return Ok(json!({ "jsonrpc": "2.0", "id": id,
                                  "error": { "code": -32602, "message": "no such tool" } }));
            }
            Some("tools/call") => json!({
                "content": [{ "type": "text", "text": "hello" }, { "type": "image", "data": "" }],
                "isError": true
            }),
            _ => Value::Null,
        };
        Ok(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }

    fn notify(&self, message: &Value) -> Result<()> {
        self.sent.lock().expect("sent").push(message.clone());
        Ok(())
    }
}

#[test]
fn a_client_initializes_lists_every_page_and_calls_tools() {
    let client = Client::connect(Box::new(Scripted::default())).expect("connect");
    assert_eq!(client.server.as_deref(), Some("files 1.2"));
    let tools = client.tools().expect("tools");
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["read", "write"]);
    // A tool without a schema takes an object.
    assert_eq!(tools[1].input_schema["type"], "object");
    let answer = client
        .call_tool(
            "read",
            &json!({ "path": "a" }),
            Duration::from_secs(1),
            &CancellationToken::new(),
        )
        .expect("call");
    assert_eq!(
        (answer.text.as_str(), answer.is_error),
        ("hello\n[image]", true)
    );
    let error = client
        .call_tool(
            "fail",
            &json!({}),
            Duration::from_secs(1),
            &CancellationToken::new(),
        )
        .expect_err("error");
    assert_eq!(error.code(), "mcp.error");
}

#[test]
fn answers_are_read_from_json_or_from_events() {
    assert_eq!(
        answer_in(r#"{"jsonrpc":"2.0","id":3,"result":{}}"#, 3).expect("json")["id"],
        3
    );
    assert_eq!(
        answer_in(r#"{"jsonrpc":"2.0","id":4,"result":{}}"#, 3),
        None
    );
    let events = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\n\
                  event: message\ndata: {\"jsonrpc\":\"2.0\",\n\
                  data: \"id\":7,\"result\":{\"ok\":true}}\n";
    assert_eq!(answer_in(events, 7).expect("event")["result"]["ok"], true);
}

#[test]
fn http_keeps_the_session_the_server_names() {
    let seen: std::sync::Arc<Mutex<Vec<Post>>> = std::sync::Arc::default();
    let log = std::sync::Arc::clone(&seen);
    let http = Http::new(
        "https://mcp.example.com/mcp".into(),
        vec![("Authorization".into(), "Bearer t".into())],
        move |post| {
            log.lock().expect("seen").push(post.clone());
            let message: Value =
                serde_json::from_str(post.body.as_deref().expect("body")).expect("json");
            Ok(Answered {
                status: if message["method"] == "boom" {
                    500
                } else {
                    200
                },
                headers: vec![("Mcp-Session-Id".into(), "s1".into())],
                body: json!({ "jsonrpc": "2.0", "id": message["id"], "result": {} }).to_string(),
            })
        },
    );
    let ask = |id: u64, method: &str| {
        http.request(
            id,
            &json!({ "jsonrpc": "2.0", "id": id, "method": method }),
            Duration::from_secs(1),
            &CancellationToken::new(),
        )
    };
    ask(1, "initialize").expect("first");
    ask(2, "tools/list").expect("second");
    assert_eq!(
        ask(3, "boom").expect_err("status").code(),
        "mcp.http-status"
    );
    let seen = seen.lock().expect("seen");
    let session = |post: &Post| {
        post.headers
            .iter()
            .find(|(name, _)| name == "Mcp-Session-Id")
            .map(|(_, value)| value.clone())
    };
    assert_eq!(session(&seen[0]), None);
    assert_eq!(session(&seen[1]).as_deref(), Some("s1"));
    assert!(
        seen[1]
            .headers
            .iter()
            .any(|(n, v)| n == "Authorization" && v == "Bearer t")
    );
}

#[test]
fn long_answers_are_cut() {
    let long = "x".repeat(150_000);
    let text = result_text(&json!({ "content": [{ "type": "text", "text": long }] }));
    assert!(text.len() < 101_000 && text.ends_with("(the rest of the answer is left out)"));
    assert_eq!(
        result_text(&json!({ "content": [], "structuredContent": { "a": 1 } })),
        r#"{"a":1}"#
    );
}

/// Not a test of its own: the server [`a_stdio_server_is_started_and_spoken_to`] starts, this
/// test program run again with `DEVFORGE_MCP_FAKE` set.
#[test]
fn fake_server() {
    use std::io::{BufRead, Write};
    if std::env::var_os("DEVFORGE_MCP_FAKE").is_none() {
        return;
    }
    let stdout = std::io::stdout();
    let send = |message: Value| {
        let mut out = stdout.lock();
        writeln!(out, "{message}").expect("write");
        out.flush().expect("flush");
    };
    // The test harness began a line of its own.
    send(json!(null));
    let mut grown = false;
    for line in std::io::stdin().lock().lines() {
        let Ok(message) = serde_json::from_str::<Value>(&line.expect("line")) else {
            continue;
        };
        let id = message["id"].clone();
        let result = match message["method"].as_str() {
            Some("initialize") => json!({ "serverInfo": { "name": "fake" },
                    "capabilities": { "resources": {}, "prompts": {} } }),
            Some("tools/list") => {
                let late = if grown {
                    vec![json!({ "name": "late" })]
                } else {
                    vec![]
                };
                json!({ "tools": ([vec![json!({ "name": "echo" })], late].concat()) })
            }
            Some("resources/list") => json!({ "resources": [
                { "uri": "note://a b", "name": "a", "title": "Note A" }] }),
            Some("resources/read") => json!({ "contents": [
                { "uri": message["params"]["uri"], "text": format!("at {}", message["params"]["uri"]) }] }),
            Some("prompts/list") => json!({ "prompts": [{ "name": "greet",
                "description": "Greets.", "arguments": [{ "name": "who", "required": true }] }] }),
            Some("prompts/get") => json!({ "messages": [{ "role": "user", "content": {
                "type": "text",
                "text": format!("Greet {}", message["params"]["arguments"]["who"]) } }] }),
            Some("tools/call") if message["params"]["name"] == "leave" => break,
            Some("tools/call") if message["params"]["name"] == "grow" => {
                grown = true;
                send(json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));
                json!({ "content": [] })
            }
            Some("tools/call") => {
                // The server asks something of its own first; the client answers it.
                send(json!({ "jsonrpc": "2.0", "id": "p", "method": "ping" }));
                json!({ "content": [{ "type": "text",
                                      "text": message["params"]["arguments"]["say"] }] })
            }
            _ => continue,
        };
        send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }
    std::process::exit(0);
}

#[test]
fn a_stdio_server_is_started_and_spoken_to() {
    let launch = super::Launch {
        command: std::env::current_exe()
            .expect("exe")
            .to_string_lossy()
            .into_owned(),
        args: vec![
            "--exact".into(),
            "mcp::tests::fake_server".into(),
            "--nocapture".into(),
            "--test-threads=1".into(),
        ],
        env: [("DEVFORGE_MCP_FAKE".to_string(), "1".to_string())].into(),
        cwd: None,
    };
    let client = Client::connect(Box::new(super::StdioServer::start(&launch).expect("start")))
        .expect("init");
    assert_eq!(client.server.as_deref(), Some("fake"));
    assert_eq!(client.tools().expect("tools")[0].name, "echo");
    let answer = client
        .call_tool(
            "echo",
            &json!({ "say": "hi" }),
            Duration::from_secs(20),
            &CancellationToken::new(),
        )
        .expect("call");
    assert_eq!(answer.text, "hi");
}
