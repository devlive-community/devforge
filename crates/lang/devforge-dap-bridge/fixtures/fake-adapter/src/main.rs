//! A debug adapter for tests. Its "program" is a text file run line by line: it stops at
//! breakpoints (a blank line's breakpoint moves to the next line with text), steps a line at a
//! time and ends after the last line, writing `done`.
//!
//! Spoken to over standard input and output, or, with `--listen <port>`, over the first
//! connection to that port. `launch` takes `{program, stopOnEntry?, fail?}`; `fail` makes it
//! refuse. `evaluate` knows `line` (the current line) and `filters` (the exception filters
//! set); `boom` fails; anything else evaluates to itself reversed. `swap` is a request of its
//! own: it answers the classes it was given as `changedClasses`, or `errorMessage`.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

use serde_json::{Value, json};

fn read_message(reader: &mut impl BufRead) -> Option<Value> {
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("Content-Length:") {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

struct Adapter<W: Write> {
    out: W,
    seq: i64,
    lines: Vec<String>,
    path: String,
    current: usize,
    /// By file: line → (id, condition, log message).
    breakpoints: BTreeMap<String, BTreeMap<usize, (i64, Option<String>, Option<String>)>>,
    next_id: i64,
    filters: Vec<String>,
    /// Whether a field is watched: every line then changes it.
    watching: bool,
    stop_on_entry: bool,
    launch_seq: Option<i64>,
}

impl<W: Write> Adapter<W> {
    fn send(&mut self, mut message: Value) {
        self.seq += 1;
        message["seq"] = json!(self.seq);
        let body = message.to_string();
        let _ = write!(self.out, "Content-Length: {}\r\n\r\n{body}", body.len());
        let _ = self.out.flush();
    }

    fn respond(&mut self, request_seq: i64, command: &str, body: Value) {
        self.send(json!({
            "type": "response", "request_seq": request_seq, "command": command,
            "success": true, "body": body,
        }));
    }

    fn refuse(&mut self, request_seq: i64, command: &str, body: Value) {
        self.send(json!({
            "type": "response", "request_seq": request_seq, "command": command,
            "success": false, "message": "refused", "body": body,
        }));
    }

    fn event(&mut self, event: &str, body: Value) {
        self.send(json!({ "type": "event", "event": event, "body": body }));
    }

    fn stop(&mut self, reason: &str, line: usize) {
        self.current = line;
        self.event(
            "stopped",
            json!({ "reason": reason, "threadId": 1, "allThreadsStopped": true }),
        );
    }

    /// Runs from `start` to the next breakpoint or the end.
    fn run_from(&mut self, start: usize) {
        let marks = self.breakpoints.get(&self.path).cloned().unwrap_or_default();
        if self.watching && start <= self.lines.len() {
            self.stop("data breakpoint", start);
            return;
        }
        for line in start..=self.lines.len() {
            if let Some((_, condition, log)) = marks.get(&line) {
                if let Some(message) = log {
                    self.event("output", json!({ "category": "console", "output": format!("log: {message}\n") }));
                    continue;
                }
                if condition.as_deref() == Some("false") {
                    continue;
                }
                self.stop("breakpoint", line);
                return;
            }
        }
        self.event("output", json!({ "category": "stdout", "output": "done\n" }));
        self.event("output", json!({ "category": "telemetry", "output": "ignored" }));
        self.end(0);
    }

    fn end(&mut self, code: i64) {
        self.event("exited", json!({ "exitCode": code }));
        self.event("terminated", json!({}));
    }

    /// Whether to go on.
    fn handle(&mut self, request: &Value) -> bool {
        let seq = request["seq"].as_i64().unwrap_or_default();
        let command = request["command"].as_str().unwrap_or_default().to_string();
        let args = &request["arguments"];
        match command.as_str() {
            "initialize" => self.respond(seq, &command, json!({
                "supportsConfigurationDoneRequest": true,
                "supportsTerminateRequest": true,
                "supportsExceptionInfoRequest": true,
                "supportsDataBreakpoints": true,
                "exceptionBreakpointFilters": [
                    { "filter": "uncaught", "label": "Uncaught", "default": true },
                    { "filter": "all", "label": "All", "default": false },
                ],
            })),
            "launch" => {
                if args["fail"].as_bool().unwrap_or(false) {
                    self.refuse(seq, &command, json!({ "error": {
                        "id": 1, "format": "cannot launch {what}", "variables": { "what": "it" },
                    }}));
                    return true;
                }
                self.path = args["program"].as_str().unwrap_or_default().to_string();
                self.lines = std::fs::read_to_string(&self.path)
                    .unwrap_or_default()
                    .lines()
                    .map(str::to_string)
                    .collect();
                self.stop_on_entry = args["stopOnEntry"].as_bool().unwrap_or(false);
                self.launch_seq = Some(seq);
                self.event("initialized", json!({}));
            }
            "setBreakpoints" => {
                let path = args["source"]["path"].as_str().unwrap_or_default().to_string();
                let text: Vec<String> = std::fs::read_to_string(&path)
                    .unwrap_or_default()
                    .lines()
                    .map(str::to_string)
                    .collect();
                let mut set = BTreeMap::new();
                let mut answers = Vec::new();
                for wanted in args["breakpoints"].as_array().into_iter().flatten() {
                    let asked = wanted["line"].as_u64().unwrap_or(0) as usize;
                    let actual = (asked..=text.len()).find(|&l| l >= 1 && !text[l - 1].trim().is_empty());
                    self.next_id += 1;
                    match actual {
                        Some(line) => {
                            set.insert(line, (
                                self.next_id,
                                wanted["condition"].as_str().map(str::to_string),
                                wanted["logMessage"].as_str().map(str::to_string),
                            ));
                            answers.push(json!({ "id": self.next_id, "verified": true, "line": line }));
                        }
                        None => answers.push(json!({
                            "id": self.next_id, "verified": false,
                            "message": format!("no code at line {asked}"),
                        })),
                    }
                }
                self.breakpoints.insert(path, set);
                self.respond(seq, &command, json!({ "breakpoints": answers }));
            }
            "setExceptionBreakpoints" => {
                self.filters = args["filters"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|f| f.as_str().map(str::to_string))
                    .collect();
                self.respond(seq, &command, json!({}));
            }
            "dataBreakpointInfo" => {
                let field = args["variablesReference"] == 11 && args["name"] == "field";
                self.respond(seq, &command, if field {
                    json!({ "dataId": "Obj#field", "description": "Obj.field : String" })
                } else {
                    json!({ "dataId": null, "description": "not a field" })
                });
            }
            "setDataBreakpoints" => {
                let wanted = args["breakpoints"].as_array().cloned().unwrap_or_default();
                self.watching = !wanted.is_empty();
                let answers: Vec<Value> = wanted
                    .iter()
                    .map(|w| json!({ "verified": w["accessType"] != "read" }))
                    .collect();
                self.respond(seq, &command, json!({ "breakpoints": answers }));
            }
            "exceptionInfo" => self.respond(seq, &command, json!({
                "exceptionId": "Oops", "description": "it broke", "breakMode": "always",
                "details": { "stackTrace": "Oops: it broke\n\tat line" },
            })),
            "swap" => {
                let body = json!({
                    "changedClasses": args["classes"], "errorMessage": args["fail"],
                });
                self.respond(seq, &command, body);
            }
            "configurationDone" => {
                self.respond(seq, &command, json!({}));
                if let Some(launch) = self.launch_seq.take() {
                    self.respond(launch, "launch", json!({}));
                }
                self.event("thread", json!({ "reason": "started", "threadId": 1 }));
                if self.stop_on_entry {
                    self.stop("entry", 1);
                } else {
                    self.run_from(1);
                }
            }
            "threads" => self.respond(seq, &command, json!({ "threads": [{ "id": 1, "name": "main" }] })),
            "stackTrace" => {
                let frames = json!([
                    { "id": 1000 + self.current, "name": "main", "line": self.current, "column": 1,
                      "source": { "path": self.path, "name": "program" } },
                    { "id": 2, "name": "<init>", "line": 0, "column": 0,
                      "source": { "name": "Lib.class" }, "presentationHint": "subtle" },
                ]);
                self.respond(seq, &command, json!({ "stackFrames": frames, "totalFrames": 2 }));
            }
            "scopes" => self.respond(seq, &command, json!({ "scopes": [
                { "name": "Locals", "variablesReference": 10, "expensive": false },
            ]})),
            "variables" => {
                let variables = match args["variablesReference"].as_i64() {
                    Some(10) => json!([
                        { "name": "line", "value": self.current.to_string(), "type": "int", "variablesReference": 0 },
                        { "name": "obj", "value": "Obj@1", "type": "Obj", "variablesReference": 11, "evaluateName": "obj" },
                    ]),
                    Some(11) => json!([{ "name": "field", "value": "\"x\"", "type": "String", "variablesReference": 0 }]),
                    _ => json!([]),
                };
                self.respond(seq, &command, json!({ "variables": variables }));
            }
            "evaluate" => {
                let expression = args["expression"].as_str().unwrap_or_default();
                match expression {
                    "boom" => self.refuse(seq, &command, json!({})),
                    "line" => {
                        let line = self.current.to_string();
                        self.respond(seq, &command, json!({ "result": line, "type": "int", "variablesReference": 0 }));
                    }
                    "filters" => {
                        let filters = self.filters.join(",");
                        self.respond(seq, &command, json!({ "result": filters, "variablesReference": 0 }));
                    }
                    other => {
                        let reversed: String = other.chars().rev().collect();
                        self.respond(seq, &command, json!({ "result": reversed, "variablesReference": 0 }));
                    }
                }
            }
            "next" | "stepIn" | "stepOut" => {
                self.respond(seq, &command, json!({}));
                if self.current >= self.lines.len() {
                    self.end(0);
                } else {
                    let next = self.current + 1;
                    self.stop("step", next);
                }
            }
            "continue" => {
                self.respond(seq, &command, json!({ "allThreadsContinued": true }));
                let next = self.current + 1;
                self.run_from(next);
            }
            "pause" => {
                self.respond(seq, &command, json!({}));
                let line = self.current;
                self.stop("pause", line);
            }
            "terminate" => {
                self.respond(seq, &command, json!({}));
                self.end(143);
            }
            "disconnect" => {
                self.respond(seq, &command, json!({}));
                return false;
            }
            _ => self.refuse(seq, &command, json!({})),
        }
        true
    }
}

fn serve(input: impl Read, output: impl Write) {
    let mut reader = BufReader::new(input);
    let mut adapter = Adapter {
        out: output,
        seq: 0,
        lines: Vec::new(),
        path: String::new(),
        current: 0,
        breakpoints: BTreeMap::new(),
        next_id: 0,
        filters: Vec::new(),
        watching: false,
        stop_on_entry: false,
        launch_seq: None,
    };
    while let Some(request) = read_message(&mut reader) {
        if request["type"] == "response" {
            continue;
        }
        if !adapter.handle(&request) {
            break;
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(port) = args.iter().position(|a| a == "--listen").and_then(|i| args.get(i + 1)) {
        let listener = TcpListener::bind(format!("127.0.0.1:{port}")).expect("listen");
        let (stream, _) = listener.accept().expect("accept");
        let input = stream.try_clone().expect("clone");
        serve(input, stream);
    } else {
        serve(std::io::stdin().lock(), std::io::stdout().lock());
    }
}
