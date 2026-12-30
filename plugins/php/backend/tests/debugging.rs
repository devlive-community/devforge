//! Debugs real scripts through the plugin's own program, where the PHP of this computer has
//! Xdebug or `DEVFORGE_TEST_XDEBUG` names one for it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::Duration;

use devforge_native::wire::{read_message, write_message};
use devforge_php_backend::{debugging, programs, run};
use serde_json::{Value, json};

const PROGRAM: &str = r#"<?php
class Order {
    private array $lines = ["tea" => 2, "cup" => [1, 2]];

    // The sum.

    function total(int $tax): int {
        $sum = 0;
        foreach ([10, 20] as $price) {
            $sum += $price;
        }
        return $sum + $tax;
    }
}
$order = new Order;
$name = "tä\"x";
echo $order->total(1) . $name . "\n";
try {
    throw new ValueError("no");
} catch (ValueError $e) {
    echo "caught\n";
}
exit(3);
"#;

struct Session {
    program: Child,
    output: BufReader<ChildStdout>,
    ide: TcpStream,
    hears: BufReader<TcpStream>,
    asked: u64,
    kept: Vec<Value>,
}

impl Session {
    fn until(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        if let Some(at) = self.kept.iter().position(&wanted) {
            return self.kept.remove(at);
        }
        loop {
            let message = read_message(&mut self.hears).expect("message");
            let message = message.expect("the adapter ended");
            if wanted(&message) {
                return message;
            }
            self.kept.push(message);
        }
    }

    fn try_ask(&mut self, command: &str, arguments: &Value) -> Value {
        self.asked += 1;
        let seq = self.asked;
        let request =
            json!({ "seq": seq, "type": "request", "command": command, "arguments": arguments });
        write_message(&mut self.ide, &request).expect("asked");
        self.until(|m| m["request_seq"] == seq)
    }

    fn ask(&mut self, command: &str, arguments: Value) -> Value {
        let answer = self.try_ask(command, &arguments);
        assert_eq!(answer["success"], true, "{answer}");
        answer["body"].clone()
    }

    /// The thread that stops next, why and on which line, and the number of its top frame.
    fn stopped(&mut self) -> (u64, String, u64, u64) {
        let told = self.until(|m| m["event"] == "stopped" || m["event"] == "terminated");
        assert_eq!(told["event"], "stopped", "{told}");
        let thread = told["body"]["threadId"].as_u64().expect("thread");
        let stack = self.ask("stackTrace", json!({ "threadId": thread }));
        let top = &stack["stackFrames"][0];
        (
            thread,
            told["body"]["reason"].as_str().unwrap_or_default().into(),
            top["line"].as_u64().unwrap_or(0),
            top["id"].as_u64().unwrap_or(0),
        )
    }

    fn value(&mut self, frame: u64, text: &str) -> String {
        let answer = self.ask("evaluate", json!({ "expression": text, "frameId": frame }));
        answer["result"].as_str().unwrap_or_default().to_string()
    }

    fn breakpoints(&mut self, file: &Path, all: Value) {
        let args = json!({ "source": { "path": file }, "breakpoints": all });
        self.ask("setBreakpoints", args);
    }

    fn finish(mut self) -> (String, Option<i32>) {
        self.until(|m| m["event"] == "terminated");
        self.ask("disconnect", json!({}));
        let mut output = String::new();
        self.output.read_to_string(&mut output).expect("output");
        (output, self.program.wait().expect("program").code())
    }
}

/// Starts what `launch` makes with PHP as the IDE does, and connects to it.
fn start(launch: impl Fn(&Path) -> Value) -> Option<Session> {
    let own = std::env::var("DEVFORGE_TEST_XDEBUG").unwrap_or_default();
    let all = programs::all().into_iter();
    let found = all
        .map(|(_, php)| php)
        .find_map(|php| Some((debugging::xdebug(&php, &own).ok()?, php)));
    let Some((xdebug, php)) = found else {
        eprintln!("skipped: no PHP with Xdebug here");
        return None;
    };
    let plugin = Path::new(env!("CARGO_BIN_EXE_devforge-php"));
    let answer = debugging::answer(launch(&php), plugin, &xdebug).expect("answer");
    let launch = &answer["launch"];
    let args = launch["args"].as_array().expect("args").iter();
    let mut program = Command::new(plugin)
        .args(args.map(|arg| arg.as_str().expect("argument")))
        .current_dir(launch["cwd"].as_str().expect("folder"))
        .stdout(Stdio::piped())
        .spawn()
        .expect("program");
    let mut output = BufReader::new(program.stdout.take().expect("stdout"));
    let mut line = String::new();
    output.read_line(&mut line).expect("line");
    assert_eq!(Some(line.trim_end()), answer["waitFor"].as_str());
    let port = answer["arguments"]["port"].as_u64().expect("port");
    let ide = TcpStream::connect(("127.0.0.1", u16::try_from(port).expect("port"))).expect("ide");
    ide.set_read_timeout(Some(Duration::from_secs(30)))
        .expect("timeout");
    let mut session = Session {
        program,
        output,
        hears: BufReader::new(ide.try_clone().expect("ide")),
        ide,
        asked: 0,
        kept: Vec::new(),
    };
    session.ask("initialize", json!({}));
    session.ask("launch", json!({}));
    session.until(|m| m["event"] == "initialized");
    Some(session)
}

/// A folder with signs that PHP and Xdebug take for more.
fn project(dir: &Path) -> PathBuf {
    let folder = dir.join("it's a 100% [ü]");
    std::fs::create_dir_all(&folder).expect("folder");
    devforge_base::path::canonical(&folder).expect("folder")
}

#[test]
fn a_script_is_stepped_through_and_looked_into() {
    let dir = tempfile::tempdir().expect("dir");
    let dir = project(dir.path());
    let file = dir.join("a.php");
    std::fs::write(&file, PROGRAM).expect("file");
    let options = run::ScriptOptions {
        file: "a.php".into(),
        ..run::ScriptOptions::default()
    };
    let Some(mut s) = start(|php| run::script(&dir, &options, php).expect("launch")) else {
        return;
    };
    let condition = json!({ "line": 10, "condition": "$price == 20" });
    // Nothing runs on line 6: the next one that does is meant.
    let message = json!({ "line": 8, "logMessage": "tax {$tax} of {$this->lines['tea'] . '!'}" });
    s.breakpoints(&file, json!([condition, message, { "line": 12 }]));
    s.ask("setExceptionBreakpoints", json!({ "filters": ["thrown"] }));
    s.ask("configurationDone", json!({}));

    let (thread, reason, line, frame) = s.stopped();
    assert_eq!((reason.as_str(), line), ("breakpoint", 10));
    let output = s.until(|m| m["event"] == "output");
    assert_eq!(output["body"]["output"], "tax 1 of 2!\n");
    let threads = s.ask("threads", json!({}));
    assert_eq!(threads["threads"][0]["name"], "a.php");
    assert_eq!(s.value(frame, "$sum + 1"), "11");
    assert_eq!(s.value(frame, "$this->lines"), "array(2)");
    let wrong = s.try_ask(
        "evaluate",
        &json!({ "expression": "nothing(", "frameId": frame }),
    );
    assert_eq!(wrong["success"], false);

    let scopes = s.ask("scopes", json!({ "frameId": frame }));
    let locals = scopes["scopes"][0]["variablesReference"].clone();
    let all = s.ask("variables", json!({ "variablesReference": locals }));
    let all = all["variables"].as_array().expect("variables").clone();
    let this = all
        .iter()
        .find(|one| one["name"] == "$this")
        .expect("$this");
    assert_eq!(this["value"], "Order");
    let inner = s.ask(
        "variables",
        json!({ "variablesReference": this["variablesReference"] }),
    );
    let lines = &inner["variables"][0];
    assert_eq!(
        (&lines["name"], &lines["value"]),
        (&json!("lines"), &json!("array(2)"))
    );
    let inner = s.ask(
        "variables",
        json!({ "variablesReference": lines["variablesReference"] }),
    );
    assert_eq!(inner["variables"][1]["value"], "array(2)", "{inner}");
    let set = |value: &str| json!({ "variablesReference": locals, "name": "$sum", "value": value });
    assert_eq!(s.ask("setVariable", set("50 * 2"))["value"], "100");
    assert_eq!(s.try_ask("setVariable", &set("nothing("))["success"], false);

    // The caller's frame.
    let stack = s.ask("stackTrace", json!({ "threadId": thread }));
    let caller = stack["stackFrames"][1]["id"].as_u64().expect("caller");
    assert_eq!(stack["stackFrames"][1]["source"]["path"], json!(file));
    assert_eq!(s.value(caller, "$name"), "\"tä\"x\"");

    s.breakpoints(&file, json!([]));
    s.ask("next", json!({ "threadId": thread }));
    let (_, reason, line, frame) = s.stopped();
    assert_eq!((reason.as_str(), line), ("step", 12));
    assert_eq!(s.value(frame, "$sum"), "120");
    s.ask("stepOut", json!({ "threadId": thread }));
    let (_, _, line, _) = s.stopped();
    assert_eq!(line, 19);
    s.ask("continue", json!({ "threadId": thread }));
    let told = s.until(|m| m["event"] == "stopped");
    assert_eq!(told["body"]["reason"], "exception");
    assert_eq!(told["body"]["text"], "ValueError: no");
    s.ask("continue", json!({ "threadId": thread }));
    let exited = s.until(|m| m["event"] == "exited");
    assert_eq!(exited["body"]["exitCode"], 3);
    assert_eq!(s.finish(), ("121tä\"x\ncaught\n".into(), Some(3)));
}

#[test]
fn each_request_to_the_server_is_a_thread() {
    let dir = tempfile::tempdir().expect("dir");
    let dir = project(dir.path());
    let file = dir.join("index.php");
    std::fs::write(&file, "<?php\n\n\n$got = $_GET['n'];\necho \"got $got\";\n").expect("file");
    let port = devforge_native::lldb::free_port().expect("port");
    let options = run::ServerOptions {
        address: format!("127.0.0.1:{port}"),
        ..run::ServerOptions::default()
    };
    let Some(mut s) = start(|php| run::server(&dir, &options, php).expect("launch")) else {
        return;
    };
    s.breakpoints(&file, json!([{ "line": 2 }]));
    s.ask("configurationDone", json!({}));
    let request = |n: u8| {
        std::thread::spawn(move || {
            let mut reached = None;
            for _ in 0..100 {
                reached = TcpStream::connect(("127.0.0.1", port)).ok();
                if reached.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let mut stream = reached.expect("server");
            let line = format!("GET /index.php?n={n} HTTP/1.0\r\n\r\n");
            stream.write_all(line.as_bytes()).expect("request");
            let mut answer = String::new();
            stream.read_to_string(&mut answer).expect("answer");
            answer
        })
    };
    for n in [1, 2] {
        let page = request(n);
        let (thread, _, line, _) = s.stopped();
        // The breakpoint is on an empty line: the next one that runs is meant.
        let moved = s.until(|m| m["event"] == "breakpoint");
        assert_eq!((line, &moved["body"]["breakpoint"]["line"]), (4, &json!(4)));
        s.ask("next", json!({ "threadId": thread }));
        let (_, _, _, frame) = s.stopped();
        assert_eq!(s.value(frame, "$got"), format!("\"{n}\""));
        s.ask("continue", json!({ "threadId": thread }));
        assert!(page.join().expect("page").ends_with(&format!("got {n}")));
    }
    // Ending the session ends the server.
    s.ask("disconnect", json!({}));
    s.program.wait().expect("program");
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}
