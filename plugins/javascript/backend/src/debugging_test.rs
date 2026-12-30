use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::Stdio;

use super::*;
use devforge_node::node::on_path;

#[test]
fn versions_are_read() {
    assert_eq!(major("v22.22.0\n"), Some(22));
    assert_eq!(major("nonsense"), None);
}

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

#[test]
fn a_program_stops_at_a_breakpoint() {
    stops(&[], |dir| dir.to_path_buf());
}

/// As in the short name of a folder on Windows (`RUNNER~1`), and with others that are escaped.
#[test]
fn a_program_in_a_folder_with_signs_stops_as_well() {
    stops(&[], |dir| {
        let folder = dir.join("RUNNER~1 [ü] 100%");
        fs::create_dir(&folder).expect("folder");
        folder
    });
}

/// As with a short name on Windows: Node.js runs the file under another name than its real one.
#[cfg(unix)]
#[test]
fn a_program_run_through_a_link_stops_as_well() {
    stops(&["--preserve-symlinks-main"], |dir| {
        fs::create_dir(dir.join("real")).expect("real");
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).expect("link");
        dir.join("link")
    });
}

fn stops(options: &[&str], project: impl Fn(&Path) -> std::path::PathBuf) {
    let Some(node) = on_path("node").filter(|node| check_version(node).is_ok()) else {
        eprintln!("skipped: no Node.js 22 here");
        return;
    };
    let dir = tempfile::tempdir().expect("project");
    let root = project(dir.path());
    let file = root.join("a.js");
    fs::write(&file, "let total = 40;\ntotal += 2;\nconsole.log(total);\n").expect("file");
    let launch = json!({ "command": node, "args": [file], "env": {}, "cwd": root });
    let answer = answer(&root, launch).expect("answer");
    let mut program = Command::new(&node)
        .args(options)
        .args([
            answer["launch"]["args"][0].as_str().expect("inspect"),
            file.to_str().expect("file"),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("program");
    let mut errors = BufReader::new(program.stderr.take().expect("stderr"));
    let mut line = String::new();
    while !line.contains(READY) {
        line.clear();
        assert!(
            errors.read_line(&mut line).expect("line") > 0,
            "the program ended"
        );
    }
    let how = adapter(&dir.path().join("data"), &on_path).expect("adapter");
    let mut child = Command::new(&node)
        .arg(how["args"][0].as_str().expect("script"))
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
    adapter.ask("attach", answer["arguments"].clone());
    let source = json!({ "source": { "path": file }, "breakpoints": [{ "line": 2 }] });
    adapter.ask("setBreakpoints", source);
    adapter.ask("setExceptionBreakpoints", json!({ "filters": [] }));
    adapter.ask("configurationDone", Value::Null);
    let top = adapter.ask_when_stopped();
    // Shown under the project's path, whatever links lead there.
    assert_eq!(
        (&top["line"], &top["source"]["path"]),
        (&json!(2), &json!(file))
    );
    let total = adapter.ask("evaluate", json!({ "expression": "total", "frameId": 1 }));
    assert_eq!(total["result"], "40");
    adapter.ask("continue", json!({ "threadId": 1 }));
    adapter.event("terminated");
    adapter.ask("disconnect", json!({}));
    assert!(program.wait().expect("program").success());
    adapter.child.wait().expect("adapter");
}

impl Adapter {
    fn ask_when_stopped(&mut self) -> Value {
        // One that ran to its end does not stop any more.
        let told = self.until(|m| m["event"] == "stopped" || m["event"] == "terminated");
        assert_eq!(told["body"]["reason"], "breakpoint", "{told}");
        self.ask("stackTrace", json!({ "threadId": 1 }))["stackFrames"][0].clone()
    }
}
