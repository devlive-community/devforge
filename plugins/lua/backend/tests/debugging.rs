//! Debugs real programs with every Lua of this computer, through the plugin's own program.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use devforge_dap_bridge::wire::{read_message, write_message};
use serde_json::{Value, json};

const PLUGIN: &str = env!("CARGO_BIN_EXE_devforge-lua");

const PROGRAM: &str = r#"local tax = 2
local function add(a, b)
  local sum = a + b
  -- nothing here

  return sum + tax
end
local order = setmetatable({ name = "tea \"x\"", 10, 20 }, { __index = { kind = "drink" } })
local made = coroutine.wrap(function(first)
  local inside = first * 2
  coroutine.yield(inside)
end)
local got = made(21)
local total = 0
for at = 1, 3 do
  total = add(total, at)
end
print("total", total, got, order.kind)
"#;

struct Session {
    program: Child,
    output: BufReader<ChildStdout>,
    adapter: Child,
    input: ChildStdin,
    hears: BufReader<ChildStdout>,
    asked: u64,
}

impl Session {
    fn until(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let message = read_message(&mut self.hears).expect("message");
            let message = message.expect("the adapter ended");
            if wanted(&message) {
                return message;
            }
        }
    }

    fn try_ask(&mut self, command: &str, arguments: &Value) -> Value {
        self.asked += 1;
        let seq = self.asked;
        let request =
            json!({ "seq": seq, "type": "request", "command": command, "arguments": arguments });
        write_message(&mut self.input, &request).expect("asked");
        self.until(|m| m["request_seq"] == seq)
    }

    fn ask(&mut self, command: &str, arguments: Value) -> Value {
        let answer = self.try_ask(command, &arguments);
        assert_eq!(answer["success"], true, "{answer}");
        answer["body"].clone()
    }

    /// Where it stops next, and why.
    fn stopped(&mut self) -> (String, u64, String) {
        let told = self.until(|m| m["event"] == "stopped" || m["event"] == "terminated");
        assert_eq!(told["event"], "stopped", "{told}");
        let top = self.ask("stackTrace", json!({ "threadId": 1 }))["stackFrames"][0].clone();
        (
            told["body"]["reason"].as_str().unwrap_or_default().into(),
            top["line"].as_u64().unwrap_or(0),
            top["name"].as_str().unwrap_or_default().into(),
        )
    }

    fn step(&mut self, how: &str) -> (String, u64, String) {
        self.ask(how, json!({ "threadId": 1 }));
        self.stopped()
    }

    fn value(&mut self, text: &str) -> String {
        let answer = self.ask("evaluate", json!({ "expression": text, "frameId": 1 }));
        answer["result"].as_str().unwrap_or_default().to_string()
    }

    fn breakpoints(&mut self, file: &Path, all: Value) -> Value {
        let args = json!({ "source": { "path": file }, "breakpoints": all });
        self.ask("setBreakpoints", args)["breakpoints"].clone()
    }

    fn finish(mut self) -> String {
        self.until(|m| m["event"] == "terminated");
        self.ask("disconnect", json!({}));
        let mut output = String::new();
        self.output.read_to_string(&mut output).expect("output");
        assert!(self.program.wait().expect("program").success(), "{output}");
        self.adapter.wait().expect("adapter");
        output
    }
}

/// Starts `file` as the IDE does, and attaches to it.
fn start(lua: &Path, dir: &Path, file: &Path, init: Option<&str>) -> Session {
    let mut env = serde_json::Map::new();
    if let Some(init) = init {
        env.insert("LUA_INIT".into(), json!(init));
    }
    let launch = json!({ "command": lua, "args": [file], "env": env, "cwd": dir });
    let answer =
        devforge_lua_backend::debugging::answer(launch, &dir.join("data")).expect("answer");
    let mut command = Command::new(lua);
    command.arg(file).current_dir(dir);
    for (name, value) in answer["launch"]["env"].as_object().expect("env") {
        command.env(name, value.as_str().expect("value"));
    }
    // This test is not the plugin's program.
    command.env("DEVFORGE_LUA_HELPER", PLUGIN);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut program = command.spawn().expect("program");
    let mut errors = BufReader::new(program.stderr.take().expect("stderr"));
    let ready = answer["waitFor"].as_str().expect("ready");
    let mut line = String::new();
    while !line.contains(ready) {
        line.clear();
        assert!(
            errors.read_line(&mut line).expect("line") > 0,
            "the program ended"
        );
    }
    std::thread::spawn(move || std::io::copy(&mut errors, &mut std::io::stderr()));
    let mut adapter = Command::new(PLUGIN)
        .arg(devforge_lua_backend::debugging::ADAPT)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("adapter");
    let mut session = Session {
        output: BufReader::new(program.stdout.take().expect("stdout")),
        program,
        input: adapter.stdin.take().expect("stdin"),
        hears: BufReader::new(adapter.stdout.take().expect("stdout")),
        adapter,
        asked: 0,
    };
    session.ask("initialize", json!({}));
    session.ask("attach", answer["arguments"].clone());
    session
}

fn luas() -> Vec<PathBuf> {
    let all = devforge_lua_backend::programs::all();
    if all.is_empty() {
        eprintln!("skipped: no Lua here");
    }
    all.into_iter().map(|(_, lua)| lua).collect()
}

/// A folder with signs that a shell and Lua take for more.
fn project(dir: &Path) -> PathBuf {
    let folder = dir.join("it's a 100% [ü]");
    std::fs::create_dir_all(&folder).expect("folder");
    folder
}

#[test]
fn a_program_is_stepped_through_and_looked_into() {
    for lua in luas() {
        eprintln!("--- {}", lua.display());
        let dir = tempfile::tempdir().expect("dir");
        let dir = project(dir.path());
        let file = dir.join("a.lua");
        std::fs::write(&file, PROGRAM).expect("file");
        let mut s = start(&lua, &dir, &file, Some("MARK = 'own'"));
        // Line 4 is a comment: the next one that runs is meant.
        let set = s.breakpoints(
            &file,
            json!([{ "line": 4, "condition": "a == 3" }, { "line": 8 }]),
        );
        assert_eq!((&set[0]["line"], &set[1]["line"]), (&json!(6), &json!(8)));
        s.ask("configurationDone", Value::Null);

        assert_eq!(s.stopped(), ("breakpoint".into(), 8, "main chunk".into()));
        assert_eq!(s.value("MARK"), r#""own""#);
        assert_eq!(s.step("next"), ("step".into(), 9, "main chunk".into()));
        assert_eq!(s.value("order.kind .. #order"), r#""drink2""#);
        let scopes = s.ask("scopes", json!({ "frameId": 1 }));
        assert_eq!(scopes["scopes"][0]["name"], "Local");
        let reference = scopes["scopes"][0]["variablesReference"].clone();
        let locals = s.ask("variables", json!({ "variablesReference": reference }));
        let order = locals["variables"].as_array().expect("variables").iter();
        let order = order
            .clone()
            .find(|v| v["name"] == "order")
            .expect("order")
            .clone();
        assert_eq!(order["value"], r#"{10, 20, name = "tea \"x\""}"#);
        let inside = s.ask(
            "variables",
            json!({ "variablesReference": order["variablesReference"] }),
        );
        let paths: Vec<&Value> = inside["variables"]
            .as_array()
            .expect("inside")
            .iter()
            .map(|v| &v["evaluateName"])
            .collect();
        assert_eq!(
            paths,
            [
                &json!("order[1]"),
                &json!("order[2]"),
                &json!("order.name"),
                &Value::Null
            ]
        );

        // Into the coroutine, out of it where it gives way, and over it.
        s.breakpoints(
            &file,
            json!([{ "line": 13 }, { "line": 6, "condition": "a == 3" }]),
        );
        assert_eq!(s.step("continue").1, 13);
        assert_eq!(s.step("stepIn").1, 10);
        assert_eq!(s.step("next").1, 11);
        assert_eq!(s.value("inside"), "42");
        assert_eq!(s.step("next").1, 14);

        // The condition: 0 + 1 + 2 is the first sum that is passed on.
        s.ask("continue", json!({ "threadId": 1 }));
        assert_eq!(s.stopped(), ("breakpoint".into(), 6, "add".into()));
        assert_eq!(
            (s.value("a"), s.value("b"), s.value("sum, tax")),
            ("3".into(), "2".into(), "5, 2".into())
        );
        // What is changed counts: a variable of the function, and one around it.
        s.ask(
            "evaluate",
            json!({ "expression": "sum = 100", "frameId": 1 }),
        );
        s.ask("evaluate", json!({ "expression": "tax = 0", "frameId": 1 }));
        // In the frame that called, too.
        assert_eq!(
            s.ask("evaluate", json!({ "expression": "at", "frameId": 2 }))["result"],
            "2"
        );
        let failed = s.try_ask(
            "evaluate",
            &json!({ "expression": "nothing.at", "frameId": 1 }),
        );
        assert_eq!(failed["success"], false);
        // The rest of the line that called.
        assert_eq!(s.step("stepOut"), ("step".into(), 16, "main chunk".into()));
        assert_eq!(s.step("next").1, 15);
        s.breakpoints(&file, json!([]));
        s.ask("continue", json!({ "threadId": 1 }));
        assert_eq!(s.finish(), "total\t103\t42\tdrink\n");
    }
}

#[test]
fn a_running_program_takes_changes_and_logs() {
    for lua in luas() {
        eprintln!("--- {}", lua.display());
        let dir = tempfile::tempdir().expect("dir");
        let dir = project(dir.path());
        std::fs::write(
            dir.join("part.lua"),
            "return function(at)\n  local twice = at * 2\n  return twice\nend\n",
        )
        .expect("part");
        let file = dir.join("a.lua");
        let text = "local part = require('part')\nlocal at = 0\nwhile not DONE do\n  at = at + 1\n  part(at)\nend\nfor i = 1, 2 do\n  part(i)\nend\nos.exit(0)\n";
        std::fs::write(&file, text).expect("file");
        let mut s = start(&lua, &dir, &file, None);
        s.ask("configurationDone", Value::Null);
        std::thread::sleep(std::time::Duration::from_millis(200));
        s.ask("pause", json!({ "threadId": 1 }));
        assert_eq!(s.stopped().0, "pause");
        s.ask("continue", json!({ "threadId": 1 }));
        // In a file that `require` found by a path from the folder.
        s.breakpoints(&dir.join("part.lua"), json!([{ "line": 3 }]));
        assert_eq!(s.stopped().1, 3);
        s.ask(
            "evaluate",
            json!({ "expression": "DONE = true", "frameId": 1 }),
        );
        s.breakpoints(
            &dir.join("part.lua"),
            json!([{ "line": 3, "logMessage": "at {at} is {twice}" }]),
        );
        s.ask("continue", json!({ "threadId": 1 }));
        assert_eq!(s.finish(), "at 1 is 2\nat 2 is 4\n");
    }
}

/// The IDE goes: the program runs on; and one that a debugged one starts is not debugged.
#[test]
fn a_program_runs_on_without_the_ide() {
    for lua in luas() {
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("a.lua");
        let text = format!(
            "local child = io.popen([['{}' -e 'print(1 + 1)']])\nprint(child:read('*a'))\nchild:close()\n",
            lua.display()
        );
        std::fs::write(&file, text).expect("file");
        let mut s = start(&lua, dir.path(), &file, None);
        s.breakpoints(&file, json!([{ "line": 1 }]));
        s.ask("configurationDone", Value::Null);
        s.stopped();
        s.ask("disconnect", json!({}));
        let mut output = String::new();
        s.output.read_to_string(&mut output).expect("output");
        assert_eq!(output, "2\n\n");
        assert!(s.program.wait().expect("program").success());
    }
}
