//! Sample process plugin: a counter that survives updates.
//!
//! Speaks the process plugin protocol on stdin/stdout: `Content-Length` framed JSON-RPC 2.0.
//! Commands: `counter.increment` (returns the new count), `counter.get`, and `counter.crash`,
//! which exits on purpose so hosts can test restarts. The count is the plugin's state.

use std::io::{self, BufRead, BufReader, Write};

use serde_json::{Value, json};

fn read_frame(reader: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().ok();
        }
    }
    let mut body = vec![0; length?];
    reader.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

fn write_frame(message: &Value) {
    let body = message.to_string();
    let mut out = io::stdout().lock();
    write!(out, "Content-Length: {}\r\n\r\n{body}", body.len()).expect("write");
    out.flush().expect("flush");
}

fn platform_error(code: &str) -> Value {
    json!({ "code": -32000, "message": code, "data": { "code": code, "params": {} } })
}

fn main() {
    let mut reader = BufReader::new(io::stdin().lock());
    let mut count: u64 = 0;
    while let Some(message) = read_frame(&mut reader) {
        let method = message["method"].as_str().unwrap_or_default();
        let params = &message["params"];
        let Some(id) = message.get("id") else {
            if method == "exit" {
                return;
            }
            continue;
        };
        let outcome = match method {
            "initialize" => Ok(json!({ "name": "counter-process" })),
            "plugin/activate" | "plugin/deactivate" | "shutdown" => Ok(Value::Null),
            "plugin/handleCommand" => match params["id"].as_str().unwrap_or_default() {
                "counter.increment" => {
                    count += 1;
                    Ok(json!(count))
                }
                "counter.get" => Ok(json!(count)),
                "counter.crash" => std::process::exit(3),
                _ => Err(platform_error("counter.unknown-command")),
            },
            "plugin/exportState" => Ok(json!(count)),
            "plugin/importState" => match params["state"].as_u64() {
                Some(value) => {
                    count = value;
                    Ok(Value::Null)
                }
                None => Err(platform_error("counter.bad-state")),
            },
            _ => Err(json!({ "code": -32601, "message": "method not found" })),
        };
        let mut reply = json!({ "jsonrpc": "2.0", "id": id });
        match outcome {
            Ok(result) => reply["result"] = result,
            Err(error) => reply["error"] = error,
        }
        write_frame(&reply);
    }
}
