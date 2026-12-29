//! Debugging with Xdebug, an extension of PHP.
//!
//! `devforge-php debug PORT XDEBUG PROGRAM ARGUMENT…` runs a program with Xdebug on (loaded from
//! XDEBUG, unless that is empty: PHP has it already) for every PHP it starts. Each script that
//! runs, such as one for each request a server answers, connects here and is a thread to the IDE,
//! which connects to PORT.
//!
//! A script cannot be told anything while it runs: breakpoints changed meanwhile hold from when
//! it stops next, and for scripts started later.

use std::collections::HashMap;
use std::io::{BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devforge_base::{Error, Result};
use devforge_native::lldb;
use devforge_native::wire::{read_message, write_message};
use serde_json::{Value, json};

use crate::engine::{self, Engine, Told, lock, quoted};
use crate::xml::Element;

/// The first argument, which has the plugin's program do this.
pub const COMMAND: &str = "debug";
/// The filter for exceptions as they are thrown.
const THROWN: &str = "thrown";
/// How many children of a value are asked for at once, and at most.
const PAGE: usize = 200;
const MOST: usize = 2000;
/// Frames of a thread before the numbers of the next one begin.
const FRAMES: u64 = 100_000;
/// How often the program is looked at.
const PAUSE: Duration = Duration::from_millis(50);
/// How long the IDE may take to end a session whose program has ended.
const LEAVE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Breakpoint {
    id: u64,
    line: usize,
    condition: String,
    message: String,
}

/// One that a script has.
#[derive(Debug, Clone)]
struct Placed {
    /// Its number with Xdebug.
    xdebug: String,
    path: PathBuf,
    asked: Breakpoint,
    line: usize,
}

/// What the IDE wants, and how often it changed.
#[derive(Debug, Default)]
struct Wanted {
    version: u64,
    files: HashMap<PathBuf, Vec<Breakpoint>>,
    thrown: bool,
}

#[derive(Debug, Default)]
struct Script {
    stopped: bool,
    /// Whether it goes on until a breakpoint, not by a step.
    running: bool,
    version: Option<u64>,
    placed: Vec<Placed>,
}

#[derive(Debug)]
struct Thread {
    id: u64,
    name: String,
    engine: Arc<Engine>,
    script: Mutex<Script>,
}

/// What a number that the IDE has for something with parts stands for.
#[derive(Debug, Clone)]
enum Holder {
    Context {
        depth: u64,
        context: String,
    },
    Property {
        depth: u64,
        context: String,
        name: String,
        count: usize,
    },
    /// The parts of what an expression made.
    Made(Vec<Element>),
}

struct Shared<W> {
    ide: Mutex<(W, u64)>,
    wanted: Mutex<Wanted>,
    threads: Mutex<HashMap<u64, Arc<Thread>>>,
    holders: Mutex<HashMap<u64, (u64, Holder)>>,
    next: AtomicU64,
}

type Answer = std::result::Result<Value, String>;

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

    fn next(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn hold(&self, thread: u64, holder: Holder) -> u64 {
        let id = self.next();
        lock(&self.holders).insert(id, (thread, holder));
        id
    }

    fn thread(&self, id: u64) -> std::result::Result<Arc<Thread>, String> {
        let thread = lock(&self.threads).get(&id).cloned();
        thread
            .filter(|thread| lock(&thread.script).stopped)
            .ok_or_else(|| "The script is running.".into())
    }

    /// Has the stopped script of `thread` know the breakpoints that are wanted by now.
    fn place(&self, thread: &Thread) {
        let mut script = lock(&thread.script);
        let (version, files, thrown) = {
            let wanted = lock(&self.wanted);
            (wanted.version, wanted.files.clone(), wanted.thrown)
        };
        if script.version == Some(version) {
            return;
        }
        let engine = &thread.engine;
        let listed = engine.ask("breakpoint_list", "", None).unwrap_or_default();
        for old in &listed.children {
            let _ = engine.ask(
                "breakpoint_remove",
                &format!("-d {}", old.value("id")),
                None,
            );
        }
        script.placed.clear();
        if thrown {
            let _ = engine.ask("breakpoint_set", "-t exception -x \"*\"", None);
        }
        for (path, breakpoints) in files {
            let address = quoted(&engine::address(&path));
            for asked in breakpoints {
                let kind = if asked.condition.is_empty() {
                    "line"
                } else {
                    "conditional"
                };
                let rest = format!("-t {kind} -f {address} -n {}", asked.line);
                let condition = Some(asked.condition.as_str()).filter(|text| !text.is_empty());
                if let Ok(set) = engine.ask("breakpoint_set", &rest, condition) {
                    script.placed.push(Placed {
                        xdebug: set.value("id").to_string(),
                        path: path.clone(),
                        line: asked.line,
                        asked,
                    });
                }
            }
        }
        script.version = Some(version);
    }

    /// Xdebug found where a breakpoint of `thread` is.
    fn resolved(&self, thread: &Thread, told: &Element) {
        let Some(found) = told.child("breakpoint") else {
            return;
        };
        let mut script = lock(&thread.script);
        let placed = script
            .placed
            .iter_mut()
            .find(|placed| placed.xdebug == found.value("id"));
        let (Some(placed), Some(line)) = (placed, found.number("lineno")) else {
            return;
        };
        placed.line = line;
        let told = json!({ "id": placed.asked.id, "verified": true, "line": line });
        drop(script);
        self.event(
            "breakpoint",
            &json!({ "reason": "changed", "breakpoint": told }),
        );
    }

    fn go(&self, thread: &Thread, how: &str) {
        self.place(thread);
        {
            let mut script = lock(&thread.script);
            script.stopped = false;
            script.running = how == "run";
        }
        lock(&self.holders).retain(|_, (owner, _)| *owner != thread.id);
        let _ = thread.engine.go(how);
    }

    /// The script of `thread` does not run any more.
    fn stopped(&self, thread: &Thread, told: &Element) {
        if told.value("status") != "break" {
            // It is through; what PHP does at the end is not debugged.
            let _ = thread.engine.go("run");
            return;
        }
        let message = told.child("message").cloned().unwrap_or_default();
        let file = engine::path(message.value("filename"));
        let line = message.number("lineno").unwrap_or(0);
        let exception = message.value("exception");
        let (running, hit) = {
            let mut script = lock(&thread.script);
            script.stopped = true;
            let hit = script
                .placed
                .iter()
                .find(|placed| Some(&placed.path) == file.as_ref() && placed.line == line)
                .map(|placed| (placed.path.clone(), placed.asked.clone()));
            (script.running, hit)
        };
        if !exception.is_empty() {
            let text = format!("{exception}: {}", message.content());
            let body = json!({ "reason": "exception", "description": text, "text": text,
                "threadId": thread.id, "allThreadsStopped": false });
            return self.event("stopped", &body);
        }
        if running && let Some((path, asked)) = &hit {
            // One that was taken away while the script ran.
            let still = lock(&self.wanted).files.get(path).is_some_and(|all| {
                all.iter().any(|one| {
                    (one.line, &one.condition, &one.message)
                        == (asked.line, &asked.condition, &asked.message)
                })
            });
            if !still {
                return self.go(thread, "run");
            }
            if !asked.message.is_empty() {
                let text = self.filled(thread, &asked.message);
                self.event(
                    "output",
                    &json!({ "category": "console", "output": text + "\n" }),
                );
                return self.go(thread, "run");
            }
        }
        let reason = if running { "breakpoint" } else { "step" };
        self.event(
            "stopped",
            &json!({ "reason": reason, "threadId": thread.id, "allThreadsStopped": false }),
        );
    }

    /// `message` with what the expressions in braces are.
    fn filled(&self, thread: &Thread, message: &str) -> String {
        let mut out = String::new();
        let mut rest = message;
        while let Some((before, (text, after))) = rest
            .split_once('{')
            .and_then(|(before, after)| Some((before, after.split_once('}')?)))
        {
            out.push_str(before);
            match made(thread, 0, text) {
                Ok(value) if value.value("type") == "string" => out.push_str(&value.content()),
                Ok(value) => out.push_str(&shown(&value)),
                Err(why) => out.push_str(&why),
            }
            rest = after;
        }
        out + rest
    }

    /// What the IDE shows of `property`; `place` is the frame and context it is in.
    fn variable(&self, thread: u64, property: &Element, place: Option<(u64, &str)>) -> Value {
        let count = property.number("numchildren").unwrap_or(0);
        let full = property.value("fullname");
        let holder = match place {
            _ if property.value("children") != "1" && count == 0 => None,
            Some((depth, context)) if !full.is_empty() => Some(Holder::Property {
                depth,
                context: context.to_string(),
                name: full.to_string(),
                count,
            }),
            _ => Some(Holder::Made(property.children.clone())),
        };
        let mut told = json!({
            "name": property.value("name"),
            "value": shown(property),
            "type": kind(property),
            "variablesReference": holder.map_or(0, |holder| self.hold(thread, holder)),
        });
        if place.is_some() && !full.is_empty() {
            told["evaluateName"] = json!(full);
        }
        told
    }

    fn variables(&self, reference: u64) -> Answer {
        let held = lock(&self.holders).get(&reference).cloned();
        let (id, holder) = held.ok_or("The script went on.")?;
        let thread = self.thread(id)?;
        let mut all = Vec::new();
        let mut add = |from: &[Element], place: Option<(u64, &str)>| {
            let properties = from.iter().filter(|one| one.name == "property");
            all.extend(properties.map(|one| self.variable(id, one, place)));
        };
        match &holder {
            Holder::Context { depth, context } => {
                let found =
                    thread
                        .engine
                        .ask("context_get", &format!("-d {depth} -c {context}"), None)?;
                add(&found.children, Some((*depth, context)));
            }
            Holder::Property {
                depth,
                context,
                name,
                count,
            } => {
                for page in 0..(*count).clamp(1, MOST).div_ceil(PAGE) {
                    let rest = format!("-n {} -d {depth} -c {context} -p {page}", quoted(name));
                    let found = thread.engine.ask("property_get", &rest, None)?;
                    let property = found.child("property").ok_or("It has no value.")?;
                    add(&property.children, Some((*depth, context)));
                }
                if *count > MOST {
                    let rest = json!({ "name": "…", "value": format!("+{}", count - MOST),
                        "variablesReference": 0 });
                    all.push(rest);
                }
            }
            Holder::Made(children) => add(children, None),
        }
        Ok(json!({ "variables": all }))
    }

    fn set(&self, args: &Value) -> Answer {
        let reference = args["variablesReference"].as_u64().unwrap_or(0);
        let held = lock(&self.holders).get(&reference).cloned();
        let (id, holder) = held.ok_or("The script went on.")?;
        let thread = self.thread(id)?;
        let name = args["name"].as_str().unwrap_or_default();
        let (depth, context, full) = match &holder {
            Holder::Context { depth, context } => (*depth, context.clone(), name.to_string()),
            Holder::Property {
                depth,
                context,
                name: whole,
                ..
            } => {
                let rest = format!("-n {} -d {depth} -c {context}", quoted(whole));
                let found = thread.engine.ask("property_get", &rest, None)?;
                let children = found.child("property").map(|one| one.children.clone());
                let child = children
                    .into_iter()
                    .flatten()
                    .find(|child| child.value("name") == name)
                    .ok_or("It has no such part.")?;
                (*depth, context.clone(), child.value("fullname").to_string())
            }
            Holder::Made(_) => return Err("What an expression made cannot be changed.".into()),
        };
        // What is not a value gives one here, before anything is changed.
        let text = args["value"].as_str().unwrap_or_default();
        made(&thread, depth, text)?;
        let place = format!("-n {} -d {depth} -c {context}", quoted(&full));
        let set = thread.engine.ask("property_set", &place, Some(text))?;
        if set.value("success") != "1" {
            return Err("It cannot be changed.".into());
        }
        let found = thread.engine.ask("property_get", &place, None)?;
        let property = found.child("property").ok_or("It has no value.")?;
        Ok(self.variable(id, property, Some((depth, &context))))
    }

    fn stack(&self, args: &Value) -> Answer {
        let id = args["threadId"].as_u64().unwrap_or(0);
        let found = self.thread(id)?.engine.ask("stack_get", "", None)?;
        let total = found.children.len();
        let start = usize::try_from(args["startFrame"].as_u64().unwrap_or(0)).unwrap_or(0);
        let levels = usize::try_from(args["levels"].as_u64().unwrap_or(0)).unwrap_or(0);
        let levels = if levels == 0 { total } else { levels };
        let frames = found.children.iter().enumerate().skip(start).take(levels);
        let frames: Vec<Value> = frames
            .map(|(depth, frame)| {
                let source = match engine::path(frame.value("filename")) {
                    Some(path) => {
                        let name = path.file_name().map(|name| name.to_string_lossy());
                        json!({ "name": name, "path": path })
                    }
                    None => json!({ "name": frame.value("filename") }),
                };
                json!({
                    "id": id * FRAMES + depth as u64,
                    "name": frame.value("where"),
                    "line": frame.number("lineno").unwrap_or(0),
                    "column": 1,
                    "source": source,
                })
            })
            .collect();
        Ok(json!({ "totalFrames": total, "stackFrames": frames }))
    }

    fn scopes(&self, args: &Value) -> Answer {
        let frame = args["frameId"].as_u64().unwrap_or(0);
        let (id, depth) = (frame / FRAMES, frame % FRAMES);
        let found = self
            .thread(id)?
            .engine
            .ask("context_names", &format!("-d {depth}"), None)?;
        let scopes = found.children.iter().map(|context| {
            let holder = Holder::Context {
                depth,
                context: context.value("id").to_string(),
            };
            let local = context.value("id") == "0";
            let mut scope = json!({
                "name": context.value("name"),
                "variablesReference": self.hold(id, holder),
                "expensive": !local,
            });
            if local {
                scope["presentationHint"] = json!("locals");
            }
            scope
        });
        Ok(json!({ "scopes": scopes.collect::<Vec<_>>() }))
    }

    fn evaluate(&self, args: &Value) -> Answer {
        let frame = args["frameId"].as_u64().unwrap_or(0);
        let (id, depth) = (frame / FRAMES, frame % FRAMES);
        let thread = self.thread(id)?;
        let text = args["expression"].as_str().unwrap_or_default().trim();
        let text = text.trim_end_matches(';');
        let named = text.starts_with('$')
            && text
                .chars()
                .all(|c| c.is_alphanumeric() || "$_->[]'\"".contains(c));
        let rest = format!("-n {} -d {depth}", quoted(text));
        let known = named
            .then(|| thread.engine.ask("property_get", &rest, None).ok())
            .flatten()
            .and_then(|found| found.child("property").cloned());
        let told = match known {
            Some(property) => self.variable(id, &property, Some((depth, "0"))),
            None => self.variable(id, &made(&thread, depth, text)?, None),
        };
        Ok(json!({
            "result": told["value"],
            "type": told["type"],
            "variablesReference": told["variablesReference"],
        }))
    }

    fn breakpoints(&self, args: &Value) -> Value {
        let path = PathBuf::from(args["source"]["path"].as_str().unwrap_or_default());
        let text = |one: &Value, key: &str| one[key].as_str().unwrap_or_default().to_string();
        let all: Vec<Breakpoint> = args["breakpoints"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|one| Breakpoint {
                id: self.next(),
                line: one["line"]
                    .as_u64()
                    .and_then(|n| n.try_into().ok())
                    .unwrap_or(0),
                condition: text(one, "condition"),
                message: text(one, "logMessage"),
            })
            .collect();
        let told: Vec<Value> = all
            .iter()
            .map(|one| json!({ "id": one.id, "verified": false, "line": one.line }))
            .collect();
        {
            let mut wanted = lock(&self.wanted);
            wanted.version += 1;
            wanted.files.insert(path, all);
        }
        json!({ "breakpoints": told })
    }

    /// Has the scripts that have stopped know what is wanted now; the others hear it later.
    fn place_all(&self) {
        let threads: Vec<_> = lock(&self.threads).values().cloned().collect();
        for thread in threads {
            if lock(&thread.script).stopped {
                self.place(&thread);
            }
        }
    }
}

/// What `text` makes in the frame at `depth`.
fn made(thread: &Thread, depth: u64, text: &str) -> std::result::Result<Element, String> {
    // Its parts can only be told with it: asking again would run it again.
    let deep = |levels: u8| {
        let _ = thread
            .engine
            .ask("feature_set", &format!("-n max_depth -v {levels}"), None);
    };
    deep(3);
    let answer = thread
        .engine
        .ask("eval", &format!("-d {depth}"), Some(text));
    deep(1);
    let answer = answer?;
    Ok(answer.child("property").cloned().unwrap_or_default())
}

fn kind(property: &Element) -> &str {
    match property.value("classname") {
        "" => property.value("type"),
        class => class,
    }
}

fn shown(property: &Element) -> String {
    let count = property.number("numchildren").unwrap_or(0);
    match property.value("type") {
        "string" => {
            let text = property.content();
            // Xdebug tells how long it is, and the beginning of a long one.
            let more = property
                .number("size")
                .is_some_and(|size| size > text.len());
            format!("\"{text}{}\"", if more { "…" } else { "" })
        }
        "array" => format!("array({count})"),
        "object" => property.value("classname").to_string(),
        "bool" if property.content() == "1" => "true".into(),
        "bool" => "false".into(),
        "" => "null".into(),
        "int" | "float" => property.content(),
        "resource" => property.content(),
        other => other.to_string(),
    }
}

/// Follows the script behind `stream` until it ends.
fn follow<W: Write + Send + 'static>(shared: &Arc<Shared<W>>, stream: TcpStream) {
    let Ok((engine, init, told)) = Engine::new(stream) else {
        return;
    };
    let file = engine::path(init.value("fileuri"));
    let name = file.as_deref().and_then(Path::file_name);
    let thread = Arc::new(Thread {
        id: shared.next(),
        name: name.map_or_else(|| "PHP".into(), |name| name.to_string_lossy().into_owned()),
        engine,
        script: Mutex::default(),
    });
    for (feature, value) in [
        ("notify_ok", "1"),
        ("resolved_breakpoints", "1"),
        ("max_depth", "1"),
        ("max_children", "200"),
        ("max_data", "4096"),
    ] {
        let _ = thread
            .engine
            .ask("feature_set", &format!("-n {feature} -v {value}"), None);
    }
    lock(&shared.threads).insert(thread.id, Arc::clone(&thread));
    let known = |reason: &str| json!({ "reason": reason, "threadId": thread.id });
    shared.event("thread", &known("started"));
    shared.go(&thread, "run");
    for told in told {
        match told {
            Told::Stopped(told) => shared.stopped(&thread, &told),
            Told::Resolved(told) => shared.resolved(&thread, &told),
        }
    }
    lock(&shared.threads).remove(&thread.id);
    shared.event("thread", &known("exited"));
}

/// What the IDE wants of the program as a whole.
#[derive(Debug, PartialEq, Eq)]
enum Order {
    Begin,
    End,
}

fn listen<W: Write + Send + 'static>(
    shared: &Arc<Shared<W>>,
    input: TcpStream,
    orders: &Sender<Order>,
) {
    let mut input = BufReader::new(input);
    while let Ok(Some(request)) = read_message(&mut input) {
        let args = &request["arguments"];
        let command = request["command"].as_str().unwrap_or_default();
        let answer: Answer = match command {
            "initialize" => Ok(json!({
                "supportsConfigurationDoneRequest": true,
                "supportsConditionalBreakpoints": true,
                "supportsLogPoints": true,
                "supportsEvaluateForHovers": true,
                "supportsSetVariable": true,
            })),
            "setBreakpoints" => Ok(shared.breakpoints(args)),
            "setExceptionBreakpoints" => {
                let filters = args["filters"].as_array();
                let mut wanted = lock(&shared.wanted);
                wanted.version += 1;
                wanted.thrown = filters.is_some_and(|all| all.iter().any(|one| one == THROWN));
                Ok(Value::Null)
            }
            "threads" => {
                let threads = lock(&shared.threads);
                let mut all: Vec<_> = threads.values().collect();
                all.sort_by_key(|thread| thread.id);
                let all = all
                    .iter()
                    .map(|one| json!({ "id": one.id, "name": one.name }));
                Ok(json!({ "threads": all.collect::<Vec<_>>() }))
            }
            "stackTrace" => shared.stack(args),
            "scopes" => shared.scopes(args),
            "variables" => shared.variables(args["variablesReference"].as_u64().unwrap_or(0)),
            "setVariable" => shared.set(args),
            "evaluate" => shared.evaluate(args),
            "pause" => Err("A PHP script that runs stops at breakpoints only.".into()),
            "continue" | "next" | "stepIn" | "stepOut" => shared
                .thread(args["threadId"].as_u64().unwrap_or(0))
                .map(|_| json!({ "allThreadsContinued": false })),
            _ => Ok(Value::Null),
        };
        let going = answer.is_ok();
        let mut message = json!({
            "type": "response",
            "request_seq": request["seq"],
            "command": command,
            "success": going,
        });
        match answer {
            Ok(body) => message["body"] = body,
            Err(why) => message["message"] = json!(why),
        }
        shared.send(message);
        // After the answer, as the IDE takes what follows for later than it.
        let how = match command {
            "launch" | "attach" => {
                shared.event("initialized", &Value::Null);
                continue;
            }
            "setBreakpoints" | "setExceptionBreakpoints" => {
                shared.place_all();
                continue;
            }
            "configurationDone" => {
                let _ = orders.send(Order::Begin);
                continue;
            }
            "disconnect" => break,
            "continue" => "run",
            "next" => "step_over",
            "stepIn" => "step_into",
            "stepOut" => "step_out",
            _ => continue,
        };
        if let Ok(thread) = shared.thread(args["threadId"].as_u64().unwrap_or(0)) {
            shared.go(&thread, how);
        }
    }
    let _ = orders.send(Order::End);
}

/// The settings that have every PHP the program starts connect to `port`.
fn settings(xdebug: &str, port: u16) -> String {
    let load = if xdebug.is_empty() {
        String::new()
    } else {
        format!("zend_extension=\"{xdebug}\"\n")
    };
    format!(
        "{load}xdebug.mode=debug\nxdebug.start_with_request=yes\nxdebug.client_host=127.0.0.1\n\
         xdebug.client_port={port}\nxdebug.discover_client_host=0\nxdebug.log_level=0\n"
    )
}

fn started(folder: &Path, program: &str, args: &[String]) -> std::io::Result<Child> {
    // An empty folder in the list is the one PHP looks in anyway.
    let mut scanned = std::env::var_os("PHP_INI_SCAN_DIR").unwrap_or_default();
    scanned.push(if cfg!(windows) { ";" } else { ":" });
    scanned.push(folder);
    Command::new(program)
        .args(args)
        .env("PHP_INI_SCAN_DIR", scanned)
        // These would win over the settings.
        .env("XDEBUG_MODE", "debug")
        .env_remove("XDEBUG_CONFIG")
        .spawn()
}

/// The exit code of `child` once it ends, or is ended for the IDE.
fn wait(child: &mut Child, orders: &Receiver<Order>) -> std::io::Result<i32> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.code().unwrap_or(1));
        }
        if !matches!(orders.recv_timeout(PAUSE), Err(RecvTimeoutError::Timeout)) {
            child.kill()?;
            return Ok(child.wait()?.code().unwrap_or(1));
        }
    }
}

fn debug(port: u16, xdebug: &str, program: &str, args: &[String]) -> std::io::Result<i32> {
    let scripts = TcpListener::bind(("127.0.0.1", 0))?;
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    println!("{}", lldb::ready(port));
    let (ide, _) = listener.accept()?;
    ide.set_nodelay(true)?;
    let shared = Arc::new(Shared {
        ide: Mutex::new((ide.try_clone()?, 0)),
        wanted: Mutex::default(),
        threads: Mutex::default(),
        holders: Mutex::default(),
        next: AtomicU64::new(0),
    });
    let (order, orders) = channel();
    let hears = Arc::clone(&shared);
    let input = ide.try_clone()?;
    std::thread::spawn(move || listen(&hears, input, &order));
    if orders.recv() != Ok(Order::Begin) {
        return Ok(1);
    }
    let folder = std::env::temp_dir().join(format!("devforge-xdebug-{}", std::process::id()));
    std::fs::create_dir(&folder)?;
    let known = scripts.local_addr()?.port();
    let follows = Arc::clone(&shared);
    std::thread::spawn(move || {
        for script in scripts.incoming().flatten() {
            let shared = Arc::clone(&follows);
            std::thread::spawn(move || follow(&shared, script));
        }
    });
    let code = std::fs::write(folder.join("devforge.ini"), settings(xdebug, known))
        .and_then(|()| started(&folder, program, args))
        .and_then(|mut child| wait(&mut child, &orders));
    // It holds nothing but the settings of this run.
    let _ = std::fs::remove_dir_all(&folder);
    if let Ok(code) = &code {
        shared.event("exited", &json!({ "exitCode": code }));
    }
    shared.event("terminated", &json!({}));
    // The IDE takes its leave; what it was told last could be lost otherwise.
    while let Ok(order) = orders.recv_timeout(LEAVE) {
        if order == Order::End {
            break;
        }
    }
    code
}

pub fn main(args: &[String]) -> i32 {
    let [port, xdebug, program, args @ ..] = args else {
        eprintln!("devforge-php: too few arguments");
        return 2;
    };
    let Ok(port) = port.parse() else {
        eprintln!("devforge-php: not a port: {port}");
        return 2;
    };
    debug(port, xdebug, program, args).unwrap_or_else(|error| {
        eprintln!("{program}: {error}");
        1
    })
}

/// What to give the PHP at `php` to have Xdebug: nothing where it has it, else the extension to
/// load, `own` or the one installed for it.
pub fn xdebug(php: &Path, own: &str) -> Result<String> {
    let has = |args: &[&str]| {
        let mut asked: Vec<&str> = args.to_vec();
        asked.extend([
            "-r",
            "echo extension_loaded('xdebug') ? 'yes' : ini_get('extension_dir');",
        ]);
        devforge_native::sdk::ask(php, &asked).unwrap_or_default()
    };
    let said = has(&[]);
    if said.trim() == "yes" {
        return Ok(String::new());
    }
    let own = own.trim();
    let extension = if own.is_empty() {
        installed(Path::new(said.trim())).ok_or_else(|| {
            Error::new("php.xdebug-missing").with("path", php.display().to_string())
        })?
    } else {
        PathBuf::from(own)
    };
    let shown = extension.display().to_string();
    if !extension.is_file() {
        return Err(Error::new("php.program-not-found").with("path", shown));
    }
    let given = format!("zend_extension={shown}");
    if has(&["-d", &given]).trim() != "yes" {
        return Err(Error::new("php.xdebug-unfit")
            .with("path", shown)
            .with("php", php.display().to_string()));
    }
    Ok(shown)
}

/// Where the PHP at `php` has its extensions.
pub fn extensions(php: &Path) -> Option<PathBuf> {
    let said = devforge_native::sdk::ask(php, &["-r", "echo ini_get('extension_dir');"])?;
    Some(PathBuf::from(said)).filter(|folder| folder.is_dir())
}

/// Xdebug among the extensions in `folder`, where PHP does not load it.
pub fn installed(folder: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(folder).ok()?.flatten();
    let mut found: Vec<PathBuf> = entries
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name == "xdebug.so" || (name.starts_with("php_xdebug") && name.ends_with(".dll"))
        })
        .collect();
    found.sort();
    found.pop()
}

/// How to debug what `launch` runs: with the plugin's program `own`, and what [`xdebug`] says.
pub fn answer(mut launch: Value, own: &Path, xdebug: &str) -> Result<Value> {
    let port = lldb::free_port()?;
    let given = launch["args"].as_array().cloned().unwrap_or_default();
    let mut args = vec![
        json!(COMMAND),
        json!(port.to_string()),
        json!(xdebug),
        launch["command"].take(),
    ];
    args.extend(given);
    launch["command"] = json!(own);
    launch["args"] = json!(args);
    Ok(lldb::answer(port, &launch))
}

#[cfg(test)]
#[path = "debugging_test.rs"]
mod tests;
