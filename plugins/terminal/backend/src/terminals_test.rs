#![cfg(unix)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

use super::{Emit, SCROLLBACK_BYTES, Terminals};
use crate::shell::ShellCommand;

type Events = Arc<Mutex<Vec<(String, String, Value)>>>;

fn terminals(program: &str, args: &[&str]) -> (Terminals, Events) {
    let events: Events = Arc::default();
    let sink = Arc::clone(&events);
    let emit: Emit = Arc::new(move |window, topic, data| {
        sink.lock()
            .expect("events")
            .push((window.into(), topic.into(), data));
    });
    let command = ShellCommand {
        program: program.into(),
        args: args.iter().map(ToString::to_string).collect(),
        ..ShellCommand::default()
    };
    (Terminals::with_emit(command, emit), events)
}

/// Waits until `done` holds for the events, or fails after a while.
fn wait(events: &Events, done: impl Fn(&[(String, String, Value)]) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(&events.lock().expect("events")) {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn exited(events: &[(String, String, Value)]) -> Option<u64> {
    events
        .iter()
        .find(|(_, topic, _)| topic == "exit")
        .and_then(|(_, _, data)| data["code"].as_u64())
}

/// The output events in order, checking each starts where the previous ended.
fn output(events: &[(String, String, Value)]) -> String {
    let mut bytes = Vec::new();
    for (_, topic, data) in events {
        if topic == "output" {
            assert_eq!(data["offset"].as_u64(), Some(bytes.len() as u64));
            let chunk = STANDARD
                .decode(data["data"].as_str().expect("data"))
                .expect("base64");
            bytes.extend(chunk);
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[test]
fn runs_in_the_folder_and_reports_the_exit_code() {
    let folder = tempfile::tempdir().expect("folder");
    let (terminals, events) = terminals("/bin/sh", &["-c", "pwd; printf \"$TERM\"; exit 3"]);
    let info = terminals
        .create("w1", Some(folder.path().to_path_buf()), 80, 24, None)
        .expect("create");
    assert_eq!(info.title, "sh");
    // A fast machine may have seen the shell end before the terminal was handed back.
    assert!(
        matches!(info.exit_code, None | Some(3)),
        "{:?}",
        info.exit_code
    );
    wait(&events, |events| exited(events).is_some());
    let events = events.lock().expect("events");
    assert!(events.iter().all(|(window, _, _)| window == "w1"));
    assert_eq!(exited(&events), Some(3));
    let text = output(&events);
    let root = folder.path().canonicalize().expect("root");
    assert!(text.contains(root.to_str().expect("utf-8")), "{text}");
    assert!(text.contains("xterm-256color"), "{text}");
    assert_eq!(terminals.list("w1")[0].exit_code, Some(3));
}

#[test]
fn a_replay_holds_what_was_produced() {
    let (terminals, events) = terminals("/bin/sh", &["-c", "printf one"]);
    let id = terminals
        .create("w1", None, 80, 24, None)
        .expect("create")
        .id;
    wait(&events, |events| exited(events).is_some());
    let replay = terminals.replay("w1", id).expect("replay");
    let text = String::from_utf8(STANDARD.decode(&replay.data).expect("base64")).expect("utf-8");
    assert_eq!(text, output(&events.lock().expect("events")));
    assert_eq!(replay.offset, text.len() as u64);
    assert_eq!(replay.exit_code, Some(0));
}

#[test]
fn takes_input_and_stops_when_closed() {
    let (terminals, events) = terminals("/bin/cat", &[]);
    let id = terminals
        .create("w1", None, 80, 24, None)
        .expect("create")
        .id;
    terminals.write("w1", id, "ping\n").expect("write");
    terminals.resize("w1", id, 120, 40).expect("resize");
    // The terminal echoes what was typed, then cat prints it.
    wait(&events, |events| {
        output(events).matches("ping").count() >= 2
    });
    terminals.close("w1", id).expect("close");
    assert!(terminals.list("w1").is_empty());
    let error = terminals.write("w1", id, "x").expect_err("closed");
    assert_eq!(error.code(), "pty.unknown");
}

#[test]
fn another_program_opens_in_a_terminal_of_its_own() {
    let (terminals, events) = terminals("/bin/cat", &[]);
    let command = ShellCommand {
        program: "/bin/echo".into(),
        args: vec!["from a container".into()],
        ..ShellCommand::default()
    };
    let info = terminals
        .open("w1", &command, "web-1".into(), None)
        .expect("open");
    assert_eq!(info.title, "web-1");
    assert_eq!(terminals.list("w1").len(), 1);
    wait(&events, |events| exited(events).is_some());
    let events = events.lock().expect("events");
    let opened = events.iter().find(|(_, topic, _)| topic == "opened");
    let (window, _, data) = opened.expect("told");
    assert_eq!(
        (window.as_str(), data["id"].as_u64()),
        ("w1", Some(info.id))
    );
    assert!(output(&events).contains("from a container"));
}

#[test]
fn terminals_belong_to_their_window() {
    let (terminals, _events) = terminals("/bin/cat", &[]);
    let id = terminals
        .create("w1", None, 80, 24, None)
        .expect("create")
        .id;
    assert!(terminals.list("w2").is_empty());
    let error = terminals.write("w2", id, "x").expect_err("other window");
    assert_eq!(error.code(), "pty.unknown");
    assert_eq!(
        terminals.replay("w2", id).expect_err("other window").code(),
        "pty.unknown"
    );
    terminals.window_closed("w1");
    assert!(terminals.list("w1").is_empty());
}

#[test]
fn a_missing_program_cannot_start() {
    let (terminals, _events) = terminals("/no/such/shell", &[]);
    let error = terminals
        .create("w1", None, 80, 24, None)
        .expect_err("missing");
    assert_eq!(error.code(), "pty.spawn-failed");
}

#[test]
fn the_scrollback_keeps_the_latest_output() {
    let (terminals, events) = terminals(
        "/bin/sh",
        &[
            "-c",
            "i=0; while [ $i -lt 9000 ]; do printf '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcde\\n'; i=$((i+1)); done; printf END",
        ],
    );
    let id = terminals
        .create("w1", None, 80, 24, None)
        .expect("create")
        .id;
    wait(&events, |events| exited(events).is_some());
    let replay = terminals.replay("w1", id).expect("replay");
    let bytes = STANDARD.decode(&replay.data).expect("base64");
    assert_eq!(bytes.len(), SCROLLBACK_BYTES);
    assert!(bytes.ends_with(b"END"));
    assert!(replay.offset > SCROLLBACK_BYTES as u64);
}

#[test]
fn there_is_a_default_shell() {
    let command = ShellCommand::user_default();
    assert!(!command.program.is_empty());
}

#[test]
fn the_latest_is_the_terminal_of_the_project_that_said_something_last() {
    let (project, other) = (
        tempfile::tempdir().expect("project"),
        tempfile::tempdir().expect("other"),
    );
    let (terminals, events) = terminals("/bin/cat", &[]);
    let open = |dir: &tempfile::TempDir| {
        let cwd = Some(dir.path().to_path_buf());
        terminals
            .create("w1", cwd, 80, 24, None)
            .expect("create")
            .id
    };
    let (first, _second, elsewhere) = (open(&project), open(&project), open(&other));
    let say = |id: u64, word: &str| {
        terminals
            .write("w1", id, &format!("{word}\n"))
            .expect("write");
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let replay = terminals.replay("w1", id).expect("replay");
            let shown = STANDARD.decode(replay.data).expect("base64");
            // Echoed as typed, then printed.
            if String::from_utf8_lossy(&shown).matches(word).count() >= 2 {
                break;
            }
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    say(first, "ours");
    say(elsewhere, "theirs");
    let (title, columns, text) = terminals.latest(project.path()).expect("latest");
    assert_eq!((title.as_str(), columns), ("cat", 80));
    assert!(text.contains("ours") && !text.contains("theirs"), "{text}");
    drop(events);
    let nowhere = tempfile::tempdir().expect("nowhere");
    assert!(terminals.latest(nowhere.path()).is_none());
}
