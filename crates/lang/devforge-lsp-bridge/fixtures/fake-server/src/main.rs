//! A language server for the bridge's tests, with its own framing so the bridge is checked
//! against an independent implementation.
//!
//! It follows documents by ranges and reports each `TODO` as a warning; it completes `alpha`
//! and `beta`, hovers with the word under the cursor in bold, and finds a word's definition at
//! its first use. On `initialized` it asks the IDE for its configuration, which `fake/config`
//! gives back. `fake/slow` is answered only when cancelled.

use std::collections::HashMap;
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
    write!(out, "Content-Length: {}\r\nContent-Type: application/json; charset=utf-8\r\n\r\n{body}", body.len())
        .expect("write");
    out.flush().expect("flush");
}

fn respond(id: &Value, result: Value) {
    write_frame(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
}

fn notify(method: &str, params: Value) {
    write_frame(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
}

/// The byte index of a line and UTF-16 character in `text`.
fn index(text: &str, position: &Value) -> usize {
    let line = position["line"].as_u64().unwrap_or(0) as usize;
    let character = position["character"].as_u64().unwrap_or(0) as usize;
    let mut start = 0;
    for _ in 0..line {
        match text[start..].find('\n') {
            Some(at) => start += at + 1,
            None => return text.len(),
        }
    }
    let mut units = 0;
    for (at, c) in text[start..].char_indices() {
        if units >= character || c == '\n' {
            return start + at;
        }
        units += c.len_utf16();
    }
    text.len()
}

/// The line and UTF-16 character of byte index `at`.
fn position(text: &str, at: usize) -> Value {
    let before = &text[..at];
    let line = before.matches('\n').count();
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    json!({ "line": line, "character": before[start..].encode_utf16().count() })
}

fn word_at(text: &str, at: usize) -> Option<(usize, usize)> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let start = text[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let end = text[at..]
        .char_indices()
        .find(|(_, c)| !is_word(*c))
        .map_or(text.len(), |(i, _)| at + i);
    (start < end).then_some((start, end))
}

/// A problem for every `TODO` of `text`.
fn problems(text: &str) -> Vec<Value> {
    text
        .match_indices("TODO")
        .map(|(at, _)| {
            json!({
                "range": { "start": position(text, at), "end": position(text, at + 4) },
                "severity": 2,
                "message": "something to do",
                "source": "fake",
            })
        })
        .collect()
}

fn publish(uri: &str, version: &Value, text: &str) {
    notify(
        "textDocument/publishDiagnostics",
        json!({ "uri": uri, "version": version, "diagnostics": problems(text) }),
    );
}

fn main() {
    let mut reader = BufReader::new(io::stdin().lock());
    let mut documents: HashMap<String, String> = HashMap::new();
    let mut configuration = Value::Null;
    let mut slow: Option<Value> = None;
    // Whether problems are told only when asked for.
    let mut pull = false;
    let mut languages: HashMap<String, Value> = HashMap::new();
    while let Some(message) = read_frame(&mut reader) {
        let method = message["method"].as_str().unwrap_or_default().to_string();
        let id = message.get("id").cloned();
        let params = &message["params"];
        if method.is_empty() {
            // An answer to one of ours.
            if id == Some(json!("config")) {
                configuration = message["result"].clone();
            }
            continue;
        }
        match method.as_str() {
            "initialize" => {
                if params["initializationOptions"]["fail"] == json!(true) {
                    write_frame(&json!({ "jsonrpc": "2.0", "id": id,
                        "error": { "code": -32603, "message": "cannot start" } }));
                    continue;
                }
                eprintln!("fake server for {}", params["rootUri"]);
                pull = params["initializationOptions"]["pull"] == json!(true);
                respond(&id.unwrap_or_default(), json!({ "capabilities": {
                    "diagnosticProvider": pull.then(|| json!({ "interFileDependencies": true })),
                    "textDocumentSync": { "openClose": true, "change": 2, "save": true },
                    "completionProvider": { "triggerCharacters": ["."] },
                    "hoverProvider": true,
                    "documentSymbolProvider": true,
                    "definitionProvider": true,
                    "implementationProvider": true,
                    "renameProvider": { "prepareProvider": true },
                    "workspace": { "textDocumentContent": { "schemes": ["jar", "fake"] } },
                } }));
            }
            "initialized" => {
                write_frame(&json!({ "jsonrpc": "2.0", "id": "config",
                    "method": "workspace/configuration",
                    "params": { "items": [{ "section": "fake" }, { "section": "other" }] } }));
                write_frame(&json!({ "jsonrpc": "2.0", "id": "progress",
                    "method": "window/workDoneProgress/create", "params": { "token": "t" } }));
            }
            "textDocument/didOpen" => {
                let doc = &params["textDocument"];
                let uri = doc["uri"].as_str().unwrap_or_default().to_string();
                let text = doc["text"].as_str().unwrap_or_default().to_string();
                if !pull {
                    publish(&uri, &doc["version"], &text);
                }
                languages.insert(uri.clone(), doc["languageId"].clone());
                documents.insert(uri, text);
            }
            "textDocument/didChange" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
                let Some(text) = documents.get_mut(uri) else { continue };
                for change in params["contentChanges"].as_array().into_iter().flatten() {
                    let insert = change["text"].as_str().unwrap_or_default();
                    match change.get("range") {
                        Some(range) => {
                            let (start, end) = (index(text, &range["start"]), index(text, &range["end"]));
                            text.replace_range(start..end, insert);
                        }
                        None => *text = insert.to_string(),
                    }
                }
                if !pull {
                    publish(uri, &params["textDocument"]["version"], text);
                }
            }
            "textDocument/diagnostic" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
                let items = documents.get(uri).map(|text| problems(text)).unwrap_or_default();
                respond(&id.unwrap_or_default(), json!({ "kind": "full", "items": items }));
            }
            "fake/language" => {
                let uri = params["uri"].as_str().unwrap_or_default();
                let language = languages.get(uri).cloned().unwrap_or_default();
                respond(&id.unwrap_or_default(), language);
            }
            "textDocument/didClose" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
                documents.remove(uri);
                notify("textDocument/publishDiagnostics", json!({ "uri": uri, "diagnostics": [] }));
            }
            "textDocument/didSave" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
                notify("window/logMessage", json!({ "type": 3, "message": format!("saved {uri}") }));
            }
            "textDocument/completion" => respond(&id.unwrap_or_default(), json!([
                { "label": "alpha", "kind": 6 }, { "label": "beta", "kind": 3 },
            ])),
            "textDocument/hover" | "textDocument/definition" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
                let text = documents.get(uri).cloned().unwrap_or_default();
                let at = index(&text, &params["position"]);
                let answer = match word_at(&text, at) {
                    None => Value::Null,
                    Some((start, end)) if method == "textDocument/hover" => json!({
                        "contents": { "kind": "markdown", "value": format!("**{}**", &text[start..end]) },
                        "range": { "start": position(&text, start), "end": position(&text, end) },
                    }),
                    Some((start, end)) => {
                        let first = text.find(&text[start..end]).unwrap_or(start);
                        json!([{ "uri": uri, "range": {
                            "start": position(&text, first),
                            "end": position(&text, first + end - start),
                        } }])
                    }
                };
                respond(&id.unwrap_or_default(), answer);
            }
            // Every later use of the word.
            // Every line that begins a word is a function of that name.
            "textDocument/documentSymbol" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
                let symbols: Vec<Value> = documents
                    .get(uri)
                    .into_iter()
                    .flat_map(|text| text.lines().enumerate())
                    .filter_map(|(line, text)| {
                        let name = text.split_whitespace().next()?;
                        let end = text.encode_utf16().count();
                        let range = json!({ "start": { "line": line, "character": 0 },
                            "end": { "line": line, "character": end } });
                        Some(json!({ "name": name, "kind": 12, "range": range, "selectionRange": range }))
                    })
                    .collect();
                respond(&id.unwrap_or_default(), json!(symbols));
            }
            "textDocument/implementation" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
                let text = documents.get(uri).cloned().unwrap_or_default();
                let at = index(&text, &params["position"]);
                let answer: Vec<Value> = word_at(&text, at)
                    .map(|(start, end)| {
                        let word = &text[start..end];
                        text.match_indices(word)
                            .filter(|(i, _)| *i > start)
                            .map(|(i, _)| json!({ "uri": uri, "range": {
                                "start": position(&text, i),
                                "end": position(&text, i + word.len()),
                            } }))
                            .collect()
                    })
                    .unwrap_or_default();
                respond(&id.unwrap_or_default(), json!(answer));
            }
            // The word, renamed wherever it is in the document.
            "textDocument/prepareRename" | "textDocument/rename" => {
                let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
                let text = documents.get(uri).cloned().unwrap_or_default();
                let at = index(&text, &params["position"]);
                let answer = match word_at(&text, at) {
                    None => Value::Null,
                    Some((start, end)) if method == "textDocument/prepareRename" => json!({
                        "range": { "start": position(&text, start), "end": position(&text, end) },
                        "placeholder": &text[start..end],
                    }),
                    Some((start, end)) => {
                        let word = &text[start..end];
                        let edits: Vec<Value> = text
                            .match_indices(word)
                            .map(|(i, _)| json!({ "range": {
                                "start": position(&text, i),
                                "end": position(&text, i + word.len()),
                            }, "newText": params["newName"] }))
                            .collect();
                        json!({ "changes": { uri: edits } })
                    }
                };
                respond(&id.unwrap_or_default(), answer);
            }
            "fake/config" => respond(&id.unwrap_or_default(), configuration.clone()),
            "fake/text" => {
                let uri = params["uri"].as_str().unwrap_or_default();
                respond(&id.unwrap_or_default(), json!(documents.get(uri)));
            }
            "fake/slow" => slow = id,
            // Tells what it is given to tell.
            "fake/tell" => {
                notify(params["method"].as_str().unwrap_or_default(), params["params"].clone());
                respond(&id.unwrap_or_default(), Value::Null);
            }
            "workspace/textDocumentContent" => {
                let uri = params["uri"].as_str().unwrap_or_default();
                respond(&id.unwrap_or_default(), json!({ "text": format!("text of {uri}") }));
            }
            // Says back what it was asked to run.
            "workspace/executeCommand" => respond(&id.unwrap_or_default(), params.clone()),
            "$/cancelRequest" => {
                if let Some(waiting) = slow.take() {
                    write_frame(&json!({ "jsonrpc": "2.0", "id": waiting,
                        "error": { "code": -32800, "message": "cancelled" } }));
                }
            }
            "shutdown" => respond(&id.unwrap_or_default(), Value::Null),
            "exit" => std::process::exit(0),
            _ => {
                if let Some(id) = id {
                    write_frame(&json!({ "jsonrpc": "2.0", "id": id,
                        "error": { "code": -32601, "message": "unknown" } }));
                }
            }
        }
    }
}
