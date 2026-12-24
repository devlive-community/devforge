//! A process plugin for tests. Implements the framing on its own, so the host's codec is
//! checked against an independent implementation.

use std::io::{self, BufRead, BufReader, Write};
use std::time::Duration;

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
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().ok();
            }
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

fn respond(id: &Value, outcome: Result<Value, Value>) {
    let mut message = json!({ "jsonrpc": "2.0", "id": id });
    match outcome {
        Ok(result) => message["result"] = result,
        Err(error) => message["error"] = error,
    }
    write_frame(&message);
}

fn platform_error(code: &str, params: Value) -> Value {
    json!({ "code": -32000, "message": code, "data": { "code": code, "params": params } })
}

struct Plugin<R> {
    reader: R,
    next_id: i64,
}

impl<R: BufRead> Plugin<R> {
    /// Calls the host and waits for the matching answer.
    fn call_host(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = format!("p{}", self.next_id);
        write_frame(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let message = read_frame(&mut self.reader).expect("host answer");
            if message["id"] == json!(id) && message.get("method").is_none() {
                return message;
            }
        }
    }

    fn command(&mut self, id: &str, args: Value) -> Result<Value, Value> {
        match id {
            "echo" => Ok(args),
            "callHost" => {
                let answer = self.call_host("host/ping", args);
                Ok(answer.get("result").cloned().unwrap_or_else(|| json!({ "error": answer["error"] })))
            }
            "notifyHost" => {
                write_frame(&json!({ "jsonrpc": "2.0", "method": "host/log", "params": args }));
                Ok(Value::Null)
            }
            "sleep" => {
                std::thread::sleep(Duration::from_millis(args.as_u64().unwrap_or(0)));
                Ok(Value::Null)
            }
            "stderr" => {
                eprintln!("{}", args.as_str().unwrap_or_default());
                Ok(Value::Null)
            }
            "env" => {
                let vars: serde_json::Map<String, Value> = std::env::vars()
                    .map(|(name, value)| (name, Value::String(value)))
                    .collect();
                Ok(Value::Object(vars))
            }
            "crash" => std::process::exit(3),
            "garbage" => {
                let mut out = io::stdout().lock();
                out.write_all(b"this is not a frame\r\n\r\n").expect("write");
                out.flush().expect("flush");
                Ok(Value::Null)
            }
            _ => Err(platform_error("echo.unknown-command", json!({ "id": id }))),
        }
    }

    fn run(&mut self) {
        let mut state = Value::Null;
        let mut ignore_exit = false;
        while let Some(message) = read_frame(&mut self.reader) {
            let method = message["method"].as_str().unwrap_or_default().to_string();
            let params = message["params"].clone();
            let Some(id) = message.get("id").cloned() else {
                match method.as_str() {
                    "exit" if !ignore_exit => return,
                    "plugin/handleEvent" => state = params["event"].clone(),
                    _ => {}
                }
                continue;
            };
            let outcome = match method.as_str() {
                "initialize" => Ok(json!({
                    "name": "echo-plugin",
                    "pluginId": params["pluginId"],
                    "protocolVersion": params["protocolVersion"],
                })),
                "plugin/activate" | "plugin/deactivate" => Ok(Value::Null),
                "plugin/handleCommand" => {
                    let command = params["id"].as_str().unwrap_or_default().to_string();
                    if command == "stubborn" {
                        ignore_exit = true;
                    }
                    self.command(&command, params["args"].clone())
                }
                // A call from the plugin's UI: sent back as an event to the caller's window,
                // and answered with what arrived; `lastEvent` answers the last IDE event.
                "plugin/uiRequest" => {
                    let method = params["method"].as_str().unwrap_or_default().to_string();
                    if method == "lastEvent" {
                        Ok(state.clone())
                    } else if method == "sleep" {
                        self.command("sleep", params["params"].clone())
                    } else if method == "host" {
                        // Asks the IDE on the UI's behalf: `{method, params}`.
                        let asked = params["params"].clone();
                        let method = asked["method"].as_str().unwrap_or_default().to_string();
                        let answer = self.call_host(&method, asked["params"].clone());
                        match answer.get("result") {
                            Some(result) => Ok(result.clone()),
                            None => Err(answer["error"].clone()),
                        }
                    } else {
                        write_frame(&json!({
                            "jsonrpc": "2.0",
                            "method": "ui/emit",
                            "params": {
                                "window": params["caller"]["window"],
                                "topic": method,
                                "data": params["params"],
                            },
                        }));
                        Ok(params.clone())
                    }
                }
                // A page of one of the plugin's view providers: announces a change of that
                // provider, then answers with what was asked.
                "plugin/viewPage" => {
                    write_frame(&json!({
                        "jsonrpc": "2.0",
                        "method": "view/changed",
                        "params": { "provider": params["provider"] },
                    }));
                    Ok(json!({
                        "items": [{
                            "name": params["provider"],
                            "caller": params["caller"],
                            "request": params["request"],
                        }],
                        "total": 1,
                    }))
                }
                // A call to an extension it contributes: answered with what arrived.
                "plugin/callExtension" => Ok(json!({
                    "plugin": std::env::var("DEVFORGE_PLUGIN_ID").unwrap_or_default(),
                    "implementation": params["implementation"],
                    "method": params["method"],
                    "args": params["args"],
                })),
                "plugin/callService" => Ok(json!({
                    "plugin": std::env::var("DEVFORGE_PLUGIN_ID").unwrap_or_default(),
                    "implementation": params["implementation"],
                    "method": params["method"],
                    "args": params["args"],
                    "caller": params["caller"],
                })),
                "plugin/exportState" => Ok(state.clone()),
                "plugin/importState" => {
                    state = params["state"].clone();
                    Ok(Value::Null)
                }
                "shutdown" => Ok(Value::Null),
                _ => Err(json!({ "code": -32601, "message": "method not found" })),
            };
            respond(&id, outcome);
        }
        if ignore_exit {
            // Ignores even a closed stdin, so the host has to kill it.
            std::thread::sleep(Duration::from_secs(60));
        }
    }
}

fn main() {
    let mut plugin = Plugin {
        reader: BufReader::new(io::stdin().lock()),
        next_id: 0,
    };
    plugin.run();
}
