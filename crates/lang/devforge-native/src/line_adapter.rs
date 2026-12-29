//! A debug adapter for languages whose programs can stop and look into themselves: a part of the
//! plugin's, written in the language, runs in the program and does that; [`adapt`] is between it
//! and the IDE, so that it needs to know neither JSON nor the Debug Adapter Protocol.
//!
//! The adapter reaches the program on a local port, and says `i` first. Then it says one command a
//! line, its parts separated by tabs, with `%`, tabs and ends of lines as `%25`, `%09`, `%0A` and
//! `%0D`:
//!
//! ```text
//! clear <path>                                       forget the breakpoints of a file
//! break <path> <line> <condition> <message> <id>     stop there, or write the message instead
//! exceptions <filter>,…                              what else to stop at
//! pause                                              stop at the next line
//! done <number>                                      all changes up to this one are said
//! go on|over|into|out                                go on; the program waits for the first one
//! stack <id>
//! scopes <id> <frame>
//! variables <id> <reference>
//! evaluate <id> <frame> <expression>
//! ```
//!
//! The program answers the last four with a line of JSON, `{ "id", "body": { "all": […] } }`, or
//! `{ "id", "body": { "result", "type", "variablesReference" } }` for an expression, or
//! `{ "id", "error" }`. It tells `{ "event": "stopped", "reason", "text" }`, and
//! `{ "event": "moved", "id", "line" }` when a breakpoint is on another line than asked for.
//!
//! One that cannot hear while it runs is told in `attach` of a file, `flag`, that has the number
//! of the last change in it.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use devforge_dap_bridge::wire::{read_message, write_message};
use serde_json::{Value, json};

/// The line of the file, whose text is given, from the given one on (both from 1) that something
/// runs of; `None` when there is none.
pub type CodeLine<'a> = dyn Fn(&Path, &str, usize) -> Option<usize> + 'a;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One command for the program.
fn command(parts: &[&str]) -> String {
    let escaped: Vec<String> = parts
        .iter()
        .map(|part| {
            part.replace('%', "%25")
                .replace('\t', "%09")
                .replace('\n', "%0A")
                .replace('\r', "%0D")
        })
        .collect();
    escaped.join("\t") + "\n"
}

/// What the program answers a request with: what the IDE asked, and where the answer goes.
struct Asked {
    seq: Value,
    command: String,
}

struct Shared<W> {
    ide: Mutex<(W, u64)>,
    program: Mutex<Option<TcpStream>>,
    asked: Mutex<HashMap<u64, Asked>>,
    stopped: Mutex<bool>,
}

impl<W: Write> Shared<W> {
    fn send(&self, mut message: Value) {
        let mut ide = lock(&self.ide);
        ide.1 += 1;
        message["seq"] = json!(ide.1);
        let _ = write_message(&mut ide.0, &message);
    }

    fn event(&self, name: &str, body: &Value) {
        self.send(json!({ "type": "event", "event": name, "body": body }));
    }

    fn answer(&self, asked: &Asked, outcome: std::result::Result<Value, String>) {
        let mut message = json!({
            "type": "response",
            "request_seq": asked.seq,
            "command": asked.command,
            "success": outcome.is_ok(),
        });
        match outcome {
            Ok(body) => message["body"] = body,
            Err(why) => message["message"] = json!(why),
        }
        self.send(message);
    }

    fn say(&self, commands: &str) {
        if let Some(program) = lock(&self.program).as_mut() {
            let _ = program.write_all(commands.as_bytes());
        }
    }

    /// A line of the program's.
    fn heard(&self, line: &str) {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if message["event"] == "stopped" {
            *lock(&self.stopped) = true;
            let body = json!({
                "reason": message["reason"],
                "text": message["text"],
                "threadId": 1,
                "allThreadsStopped": true,
            });
            return self.event("stopped", &body);
        }
        if message["event"] == "moved" {
            let moved = json!({ "id": message["id"], "verified": true, "line": message["line"] });
            return self.event(
                "breakpoint",
                &json!({ "reason": "changed", "breakpoint": moved }),
            );
        }
        let asked = message["id"]
            .as_u64()
            .and_then(|id| lock(&self.asked).remove(&id));
        let Some(asked) = asked else {
            return;
        };
        if let Some(why) = message["error"].as_str() {
            return self.answer(&asked, Err(why.to_string()));
        }
        let all = &message["body"]["all"];
        let body = match asked.command.as_str() {
            "stackTrace" => {
                let frames = all.as_array().into_iter().flatten().map(|frame| {
                    let mut frame = frame.clone();
                    let path = frame["path"].as_str().map(PathBuf::from);
                    let name = path.as_ref().and_then(|path| path.file_name());
                    frame["source"] = match &path {
                        Some(path) => {
                            json!({ "name": name.map(|n| n.to_string_lossy()), "path": path })
                        }
                        None => json!({ "name": frame["source"] }),
                    };
                    frame
                });
                let frames: Vec<Value> = frames.collect();
                json!({ "totalFrames": frames.len(), "stackFrames": frames })
            }
            "scopes" => json!({ "scopes": all }),
            "variables" => json!({ "variables": all }),
            _ => message["body"].clone(),
        };
        self.answer(&asked, Ok(body));
    }
}

/// The debug adapter, between the IDE at `input` and `output` and the program.
pub fn adapt(
    mut input: impl BufRead,
    output: impl Write + Send + 'static,
    code_line: &CodeLine<'_>,
) {
    let shared = Arc::new(Shared {
        ide: Mutex::new((output, 0)),
        program: Mutex::default(),
        asked: Mutex::default(),
        stopped: Mutex::new(false),
    });
    let mut flag = PathBuf::new();
    let (mut changes, mut ids, mut breakpoints) = (0_u64, 0_u64, 0_u64);
    while let Ok(Some(request)) = read_message(&mut input) {
        let asked = Asked {
            seq: request["seq"].clone(),
            command: request["command"].as_str().unwrap_or_default().to_string(),
        };
        let args = &request["arguments"];
        let stopped = *lock(&shared.stopped);
        // What a running program takes up when it next looks.
        let mut change = |commands: &str| {
            changes += 1;
            shared.say(&format!(
                "{commands}{}",
                command(&["done", &changes.to_string()])
            ));
            let _ = std::fs::write(&flag, format!("{changes}\n"));
        };
        match asked.command.as_str() {
            "initialize" => shared.answer(
                &asked,
                Ok(json!({
                    "supportsConfigurationDoneRequest": true,
                    "supportsConditionalBreakpoints": true,
                    "supportsLogPoints": true,
                    "supportsEvaluateForHovers": true,
                })),
            ),
            "attach" => {
                let port = args["port"]
                    .as_u64()
                    .and_then(|port| u16::try_from(port).ok());
                let reached =
                    TcpStream::connect(("127.0.0.1", port.unwrap_or(0))).and_then(|mut stream| {
                        stream.set_nodelay(true)?;
                        stream.write_all(b"i")?;
                        Ok((stream.try_clone()?, stream))
                    });
                match reached {
                    Ok((program, hears)) => {
                        *lock(&shared.program) = Some(program);
                        flag = args["flag"].as_str().unwrap_or_default().into();
                        let heard = Arc::clone(&shared);
                        std::thread::spawn(move || {
                            let mut hears = BufReader::new(hears);
                            let mut line = Vec::new();
                            while matches!(hears.read_until(b'\n', &mut line), Ok(count) if count > 0)
                            {
                                heard.heard(&String::from_utf8_lossy(&line));
                                line.clear();
                            }
                            heard.event("terminated", &json!({}));
                        });
                        shared.answer(&asked, Ok(Value::Null));
                        shared.event("initialized", &Value::Null);
                    }
                    Err(e) => shared.answer(&asked, Err(e.to_string())),
                }
            }
            "setBreakpoints" => {
                let path = PathBuf::from(args["source"]["path"].as_str().unwrap_or_default());
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                // The program may know the file by where links lead.
                let mut names = vec![path.clone()];
                names.extend(path.canonicalize().ok().filter(|real| *real != path));
                let names: Vec<String> = names
                    .iter()
                    .map(|name| {
                        name.to_string_lossy()
                            .trim_start_matches(r"\\?\")
                            .replace('\\', "/")
                    })
                    .collect();
                let mut commands: String =
                    names.iter().map(|name| command(&["clear", name])).collect();
                let mut told = Vec::new();
                for wanted in args["breakpoints"].as_array().into_iter().flatten() {
                    breakpoints += 1;
                    let line = wanted["line"].as_u64().unwrap_or(0);
                    let found = code_line(&path, &text, usize::try_from(line).unwrap_or(0));
                    told.push(json!({
                        "id": breakpoints,
                        "verified": found.is_some(),
                        "line": found.unwrap_or(usize::try_from(line).unwrap_or(0)),
                    }));
                    let Some(found) = found.map(|line| line.to_string()) else {
                        continue;
                    };
                    let id = breakpoints.to_string();
                    let of = |key: &str| wanted[key].as_str().unwrap_or_default();
                    for name in &names {
                        let parts = [
                            "break",
                            name,
                            &found,
                            of("condition"),
                            of("logMessage"),
                            &id,
                        ];
                        commands += &command(&parts);
                    }
                }
                change(&commands);
                shared.answer(&asked, Ok(json!({ "breakpoints": told })));
            }
            "setExceptionBreakpoints" => {
                let filters = args["filters"].as_array().into_iter().flatten();
                let filters: Vec<&str> = filters.filter_map(Value::as_str).collect();
                change(&command(&["exceptions", &filters.join(",")]));
                shared.answer(&asked, Ok(Value::Null));
            }
            "configurationDone" => {
                shared.answer(&asked, Ok(Value::Null));
                // The program has not begun: it waits for this.
                shared.say(&command(&["go", "on"]));
            }
            "threads" => {
                let threads = json!({ "threads": [{ "id": 1, "name": "main" }] });
                shared.answer(&asked, Ok(threads));
            }
            "pause" => {
                if !stopped {
                    change(&command(&["pause"]));
                }
                shared.answer(&asked, Ok(Value::Null));
            }
            "continue" | "next" | "stepIn" | "stepOut" => {
                let how = match asked.command.as_str() {
                    "continue" => "on",
                    "next" => "over",
                    "stepIn" => "into",
                    _ => "out",
                };
                // Before the program can stop again.
                *lock(&shared.stopped) = false;
                shared.answer(&asked, Ok(json!({ "allThreadsContinued": true })));
                if stopped {
                    shared.say(&command(&["go", how]));
                }
            }
            "stackTrace" | "scopes" | "variables" | "evaluate" => {
                if !stopped {
                    shared.answer(&asked, Err("The program is running.".into()));
                    continue;
                }
                ids += 1;
                let id = ids.to_string();
                let number = |key: &str| args[key].as_u64().unwrap_or(0).to_string();
                let line = match asked.command.as_str() {
                    "stackTrace" => command(&["stack", &id]),
                    "scopes" => command(&["scopes", &id, &number("frameId")]),
                    "variables" => command(&["variables", &id, &number("variablesReference")]),
                    _ => {
                        let text = args["expression"].as_str().unwrap_or_default();
                        command(&["evaluate", &id, &number("frameId"), text])
                    }
                };
                lock(&shared.asked).insert(ids, asked);
                shared.say(&line);
            }
            "disconnect" => {
                // Without the IDE the program runs on by itself.
                if let Some(program) = lock(&shared.program).take() {
                    let _ = program.shutdown(Shutdown::Both);
                }
                shared.answer(&asked, Ok(Value::Null));
                break;
            }
            _ => shared.answer(&asked, Ok(Value::Null)),
        }
    }
    if !flag.as_os_str().is_empty() {
        let _ = std::fs::remove_file(&flag);
    }
}

#[cfg(test)]
#[path = "line_adapter_test.rs"]
mod tests;
