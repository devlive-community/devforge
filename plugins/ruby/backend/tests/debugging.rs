//! Debugs real programs with every Ruby of this computer, through the plugin's own program.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use devforge_dap_bridge::wire::{read_message, write_message};
use serde_json::{Value, json};

const PLUGIN: &str = env!("CARGO_BIN_EXE_devforge-ruby");

/// How long the adapter may say nothing: a test that waits for ever tells nobody why.
const PATIENCE: Duration = Duration::from_secs(60);

const PROGRAM: &str = r#"class Order
  attr_reader :lines
  def initialize
    @lines = { "tea" => 2, cup: [1, 2] }
  end

  # The sum.

  def total(tax)
    sum = 0
    [10, 20].each do |price|
      sum += price
    end
    sum + tax
  end
  define_method(:twice) do |tax|
    total(tax) * 2
  end
end
order = Order.new
name = "x"
puts order.total(1).to_s + name
puts order.twice(1)
begin
  Integer("no")
rescue ArgumentError
  puts "caught"
end
"#;

struct Session {
    program: Child,
    output: BufReader<ChildStdout>,
    adapter: Child,
    input: ChildStdin,
    hears: Receiver<Value>,
    asked: u64,
}

impl Session {
    fn until(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let message = self.hears.recv_timeout(PATIENCE);
            let message = message.expect("the adapter ended or said nothing");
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
        let output = output.replace("\r\n", "\n");
        assert!(self.program.wait().expect("program").success(), "{output}");
        self.adapter.wait().expect("adapter");
        output
    }
}

/// Starts `file` as the IDE does, and attaches to it.
fn start(ruby: &Path, dir: &Path, file: &Path, init: Option<&str>) -> Session {
    let mut env = serde_json::Map::new();
    if let Some(init) = init {
        env.insert("RUBYOPT".into(), json!(init));
    }
    let launch = json!({ "command": ruby, "args": [file], "env": env, "cwd": dir });
    let answer =
        devforge_ruby_backend::debugging::answer(launch, &dir.join("data")).expect("answer");
    let mut command = Command::new(ruby);
    command.arg(file).current_dir(dir);
    for (name, value) in answer["launch"]["env"].as_object().expect("env") {
        command.env(name, value.as_str().expect("value"));
    }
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
        .arg(devforge_ruby_backend::debugging::ADAPT)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("adapter");
    let mut said = BufReader::new(adapter.stdout.take().expect("stdout"));
    let (tell, hears) = channel();
    std::thread::spawn(move || {
        while let Ok(Some(message)) = read_message(&mut said) {
            if tell.send(message).is_err() {
                break;
            }
        }
    });
    let mut session = Session {
        output: BufReader::new(program.stdout.take().expect("stdout")),
        program,
        input: adapter.stdin.take().expect("stdin"),
        hears,
        adapter,
        asked: 0,
    };
    session.ask("initialize", json!({}));
    session.ask("attach", answer["arguments"].clone());
    session
}

fn rubies() -> Vec<PathBuf> {
    let all = devforge_ruby_backend::programs::all();
    if all.is_empty() {
        eprintln!("skipped: no Ruby here");
    }
    all.into_iter().map(|(_, ruby)| ruby).collect()
}

/// A folder with signs that a shell and Ruby take for more.
fn project(dir: &Path) -> PathBuf {
    let folder = dir.join("it's a 100% [ü]");
    std::fs::create_dir_all(&folder).expect("folder");
    devforge_base::path::canonical(&folder).expect("folder")
}

#[test]
fn a_program_is_stepped_through_and_looked_into() {
    for ruby in rubies() {
        eprintln!("--- {}", ruby.display());
        let dir = tempfile::tempdir().expect("dir");
        let dir = project(dir.path());
        let file = dir.join("a.rb");
        std::fs::write(&file, PROGRAM).expect("file");
        let mut s = start(&ruby, &dir, &file, None);
        // Line 7 is a comment: the next one that runs is meant.
        s.breakpoints(&file, json!([{ "line": 7 }]));
        let moved = s.until(|m| m["event"] == "breakpoint");
        assert_eq!(moved["body"]["breakpoint"]["line"], 9);
        let condition = json!({ "line": 12, "condition": "price == 20" });
        s.breakpoints(&file, json!([{ "line": 21 }, condition]));
        s.ask("configurationDone", Value::Null);

        assert_eq!(s.stopped(), ("breakpoint".into(), 21, "<main>".into()));
        let scopes = s.ask("scopes", json!({ "frameId": 1 }));
        let reference = scopes["scopes"][0]["variablesReference"].clone();
        let locals = s.ask("variables", json!({ "variablesReference": reference }));
        let locals = locals["variables"].as_array().expect("variables").clone();
        let order = locals.iter().find(|v| v["name"] == "order").expect("order");
        assert_eq!(order["type"], "Order");
        let reference = &order["variablesReference"];
        let inside = s.ask("variables", json!({ "variablesReference": reference }));
        assert_eq!(inside["variables"][0]["name"], "@lines");
        let path = inside["variables"][0]["evaluateName"]
            .as_str()
            .expect("path");
        assert_eq!(s.value(&format!("{path}[\"tea\"]")), "2");
        assert_eq!(s.step("next").1, 22);

        // In the block, with the variables of all that called it.
        s.ask("continue", json!({ "threadId": 1 }));
        assert_eq!(s.stopped().1, 12);
        assert_eq!(
            (s.value("price"), s.value("sum"), s.value("@lines.size")),
            ("20".into(), "10".into(), "2".into())
        );
        let stack = s.ask("stackTrace", json!({ "threadId": 1 }));
        let lines: Vec<u64> = stack["stackFrames"]
            .as_array()
            .expect("frames")
            .iter()
            .filter_map(|f| f["line"].as_u64())
            .collect();
        assert_eq!(lines, [12, 11, 22]);
        assert_eq!(stack["stackFrames"][0]["source"]["path"], json!(file));
        assert_eq!(
            s.ask("evaluate", json!({ "expression": "tax", "frameId": 2 }))["result"],
            "1"
        );
        assert_eq!(
            s.ask("evaluate", json!({ "expression": "name", "frameId": 3 }))["result"],
            "\"x\""
        );
        let failed = s.try_ask(
            "evaluate",
            &json!({ "expression": "nothing", "frameId": 1 }),
        );
        assert_eq!(failed["success"], false);
        // What is changed counts.
        s.ask(
            "evaluate",
            json!({ "expression": "sum = 100", "frameId": 1 }),
        );
        assert_eq!(s.step("next").1, 14);
        assert_eq!(s.value("sum"), "120");
        // The line that called.
        assert_eq!(s.step("stepOut"), ("step".into(), 22, "<main>".into()));
        assert_eq!(s.step("next").1, 23);
        // Into the method that is made of a block, and what that calls.
        assert_eq!(s.step("stepIn").1, 17);
        assert_eq!(s.step("stepIn").1, 10);
        assert_eq!(
            s.ask("evaluate", json!({ "expression": "tax", "frameId": 2 }))["result"],
            "1"
        );
        assert_eq!(
            s.ask("evaluate", json!({ "expression": "name", "frameId": 3 }))["result"],
            "\"x\""
        );

        s.breakpoints(&file, json!([]));
        s.ask("setExceptionBreakpoints", json!({ "filters": ["raised"] }));
        s.ask("continue", json!({ "threadId": 1 }));
        assert_eq!((s.stopped().1, s.value("name")), (25, "\"x\"".into()));
        s.ask("continue", json!({ "threadId": 1 }));
        assert_eq!(s.finish(), "121x\n62\ncaught\n");
    }
}

#[test]
fn a_running_program_takes_changes_and_logs() {
    for ruby in rubies() {
        let dir = tempfile::tempdir().expect("dir");
        let dir = project(dir.path());
        let part = dir.join("part.rb");
        std::fs::write(&part, "def part(at)\n  twice = at * 2\n  twice\nend\n").expect("part");
        let file = dir.join("a.rb");
        let text = "require_relative 'part'\nat = 0\nuntil $done\n  at += 1\n  part(at)\n  sleep 0.001\nend\n2.times do |i|\n  part(i + 1)\nend\nexit!(0) if ENV['NEVER']\n";
        std::fs::write(&file, text).expect("file");
        // An option of the user's own still counts.
        let mut s = start(&ruby, &dir, &file, Some("-rset"));
        s.ask("configurationDone", Value::Null);
        std::thread::sleep(Duration::from_millis(200));
        s.ask("pause", json!({ "threadId": 1 }));
        assert_eq!(s.stopped().0, "pause");
        s.ask("continue", json!({ "threadId": 1 }));
        s.breakpoints(&part, json!([{ "line": 3 }]));
        assert_eq!(s.stopped().1, 3);
        s.ask(
            "evaluate",
            json!({ "expression": "$done = true", "frameId": 1 }),
        );
        let log = json!([{ "line": 3, "logMessage": "at {at} is {twice}" }]);
        s.breakpoints(&part, log);
        s.ask("continue", json!({ "threadId": 1 }));
        assert_eq!(s.finish(), "at 1 is 2\nat 2 is 4\n");
    }
}

/// The IDE goes: the program runs on; and one that a debugged one starts is not debugged.
#[test]
fn a_program_runs_on_without_the_ide() {
    for ruby in rubies() {
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("a.rb");
        let text = "at = 1\nputs IO.popen([RbConfig.ruby, '-e', 'puts 1 + 1'], &:read)\n";
        std::fs::write(&file, text).expect("file");
        let mut s = start(&ruby, dir.path(), &file, None);
        s.breakpoints(&file, json!([{ "line": 1 }]));
        s.ask("configurationDone", Value::Null);
        s.stopped();
        s.ask("disconnect", json!({}));
        let mut output = String::new();
        s.output.read_to_string(&mut output).expect("output");
        assert_eq!(output.trim_end(), "2");
        assert!(s.program.wait().expect("program").success());
    }
}
