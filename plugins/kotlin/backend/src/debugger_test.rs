//! The debug adapter (`jvm/kotlin-debugger`), built here and run with a small Java program: the
//! Kotlin compiler is not at hand. What the adapter makes of Kotlin's own classes is seen in the
//! page's click test.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

/// Asks the adapter `requests` in turn and reads its messages until `last` says so.
struct Adapter {
    child: std::process::Child,
    output: BufReader<std::process::ChildStdout>,
    asked: u64,
}

impl Adapter {
    fn read(&mut self) -> Value {
        let mut length = 0;
        loop {
            let mut line = String::new();
            assert!(
                self.output.read_line(&mut line).expect("header") > 0,
                "the adapter ended"
            );
            if line.trim().is_empty() {
                break;
            }
            if let Some(n) = line.trim().strip_prefix("Content-Length: ") {
                length = n.parse().expect("length");
            }
        }
        let mut body = vec![0; length];
        self.output.read_exact(&mut body).expect("body");
        serde_json::from_slice(&body).expect("message")
    }

    fn until(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        loop {
            let message = self.read();
            if wanted(&message) {
                return message;
            }
        }
    }

    fn ask(&mut self, command: &str, arguments: Value) -> Value {
        self.asked += 1;
        let seq = self.asked;
        let text =
            json!({ "seq": seq, "type": "request", "command": command, "arguments": arguments })
                .to_string();
        let input = self.child.stdin.as_mut().expect("stdin");
        write!(input, "Content-Length: {}\r\n\r\n{text}", text.len()).expect("asked");
        let answer = self.until(|m| m["request_seq"] == seq);
        assert_eq!(answer["success"], true, "{answer}");
        answer["body"].clone()
    }

    fn event(&mut self, name: &str) -> Value {
        self.until(|m| m["event"] == name)["body"].clone()
    }
}

/// The program `name` of a JDK the adapter runs on.
fn jdk(name: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("JAVA_HOME")?);
    let release = fs::read_to_string(home.join("release")).ok()?;
    let version = release.split("JAVA_VERSION=\"").nth(1)?;
    let major: u32 = version.split(['.', '"', '-']).next()?.parse().ok()?;
    let program = home
        .join("bin")
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    (major >= 17 && program.is_file()).then_some(program)
}

fn compile(javac: &Path, sources: &[PathBuf], to: &Path) {
    let done = Command::new(javac)
        .args(["-encoding", "UTF-8", "-g", "-d"])
        .arg(to)
        .args(sources)
        .output()
        .expect("javac");
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
}

const PROGRAM: &str = r#"package shop;
import java.util.*;
public class Cart {
    final List<String> names = new ArrayList<>(List.of("tea", "cup"));
    static int seen = 0;
    int size() { return names.size(); }
    public static void main(String[] args) {
        Cart cart = new Cart();
        for (int i = 0; i < 5; i++) {
            seen += i;
        }
        System.out.println(cart.size());
        try {
            throw new IllegalStateException("oops");
        } catch (IllegalStateException e) {
            seen = 0;
        }
    }
}
"#;

#[test]
fn a_program_is_stopped_looked_at_and_stepped_through() {
    let (Some(java), Some(javac)) = (jdk("java"), jdk("javac")) else {
        eprintln!("skipped: JAVA_HOME names no JDK 17 or later");
        return;
    };
    let dir = tempfile::tempdir().expect("folder");
    let root = dir.path();
    let code = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../jvm/kotlin-debugger/src/org/devlive/devforge/kotlin/debug");
    let sources: Vec<PathBuf> = fs::read_dir(code)
        .expect("sources")
        .map(|entry| entry.expect("source").path())
        .collect();
    compile(&javac, &sources, &root.join("adapter"));
    let file = root.join("src").join("shop").join("Cart.java");
    fs::create_dir_all(file.parent().expect("folder")).expect("folder");
    fs::write(&file, PROGRAM).expect("program");
    compile(&javac, std::slice::from_ref(&file), &root.join("classes"));

    let mut program = Command::new(&java)
        .args([
            "-agentlib:jdwp=transport=dt_socket,server=y,suspend=y,address=127.0.0.1:0",
            "-cp",
        ])
        .arg(root.join("classes"))
        .arg("shop.Cart")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("program");
    let mut printed = BufReader::new(program.stdout.take().expect("stdout"));
    let mut line = String::new();
    printed.read_line(&mut line).expect("line");
    let port: u16 = line
        .rsplit(':')
        .next()
        .and_then(|port| port.trim().parse().ok())
        .expect("the port it listens on");

    let mut child = Command::new(&java)
        .arg("-cp")
        .arg(root.join("adapter"))
        .arg("org.devlive.devforge.kotlin.debug.Main")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("adapter");
    let output = BufReader::new(child.stdout.take().expect("stdout"));
    let mut adapter = Adapter {
        child,
        output,
        asked: 0,
    };
    adapter.ask("initialize", json!({}));
    adapter.ask(
        "attach",
        json!({ "hostName": "127.0.0.1", "port": port, "sources": [root.join("src")] }),
    );
    adapter.ask(
        "setBreakpoints",
        json!({ "source": { "path": file }, "breakpoints": [
            { "line": 10, "condition": "i == 3 && cart.names[0] == \"tea\"" },
            { "line": 12, "logMessage": "seen {seen}" },
        ] }),
    );
    adapter.ask("setExceptionBreakpoints", json!({ "filters": ["caught"] }));
    adapter.ask("configurationDone", Value::Null);

    let (thread, top) = adapter.stopped("breakpoint");
    assert_eq!(
        (&top["line"], &top["source"]["path"]),
        (&json!(10), &json!(file))
    );
    for (expression, value) in [
        ("cart.size() * 2 + i", "7"),
        ("cart.names[1]", "\"cup\""),
        ("cart.names.size", "2"),
        ("seen", "3"),
        ("i > 3 || args.size == 0", "true"),
    ] {
        let asked = json!({ "expression": expression, "frameId": top["id"] });
        assert_eq!(
            adapter.ask("evaluate", asked)["result"],
            value,
            "{expression}"
        );
    }
    let scope = &adapter.ask("scopes", json!({ "frameId": top["id"] }))["scopes"][0];
    let all = json!({ "variablesReference": scope["variablesReference"] });
    let variables = adapter.ask("variables", all);
    let names: Vec<&str> = variables["variables"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["name"].as_str())
        .collect();
    assert_eq!(names, ["args", "cart", "i"]);

    adapter.ask("next", json!({ "threadId": thread }));
    assert_eq!(adapter.stopped("step").1["line"], 9);
    adapter.ask("continue", json!({ "threadId": thread }));
    let logged = adapter.event("output");
    assert_eq!(logged["output"], "seen 10\n");
    let (_, top) = adapter.stopped("exception");
    assert_eq!(top["line"], 14);
    let told = adapter.ask("exceptionInfo", json!({ "threadId": thread }));
    assert_eq!(told["description"], "oops");
    adapter.ask("continue", json!({ "threadId": thread }));
    adapter.event("terminated");
    adapter.ask("disconnect", json!({}));
    assert!(program.wait().expect("program").success());
    adapter.child.wait().expect("adapter");
}

impl Adapter {
    /// The thread that stopped for `reason` and its top frame.
    fn stopped(&mut self, reason: &str) -> (Value, Value) {
        let event = self.event("stopped");
        assert_eq!(event["reason"], reason);
        let thread = event["threadId"].clone();
        let stack = self.ask("stackTrace", json!({ "threadId": thread }));
        (thread, stack["stackFrames"][0].clone())
    }
}
