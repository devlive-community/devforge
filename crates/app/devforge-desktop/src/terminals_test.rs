#![cfg(unix)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use devforge_base::CancellationToken;

use super::{SCROLLBACK_BYTES, ShellCommand, Terminals};
use crate::testing::FakeShell;

fn terminals(program: &str, args: &[&str]) -> (Terminals, tempfile::TempDir) {
    let project = tempfile::tempdir().expect("project");
    let shell = Arc::new(FakeShell::default());
    shell
        .projects
        .lock()
        .expect("projects")
        .insert("w1".into(), project.path().to_path_buf());
    let command = ShellCommand {
        program: program.into(),
        args: args.iter().map(ToString::to_string).collect(),
    };
    (Terminals::new(shell, command), project)
}

/// Everything the terminal prints until its shell ends.
fn read_all(terminals: &Terminals, id: u64) -> (String, Option<u32>) {
    let mut seen = Vec::new();
    let code = terminals
        .attach("w1", id, &CancellationToken::new(), &mut |bytes| {
            seen.extend(bytes);
        })
        .expect("attach");
    (String::from_utf8_lossy(&seen).into_owned(), code)
}

#[test]
fn runs_in_the_project_and_reports_the_exit_code() {
    let (terminals, project) = terminals("/bin/sh", &["-c", "pwd; printf \"$TERM\"; exit 3"]);
    let info = terminals.create("w1", None, 80, 24).expect("create");
    assert_eq!(info.title, "sh");
    assert_eq!(info.exit_code, None);
    let (text, code) = read_all(&terminals, info.id);
    let root = project.path().canonicalize().expect("root");
    assert!(text.contains(root.to_str().expect("utf-8")), "{text}");
    assert!(text.contains("xterm-256color"), "{text}");
    assert_eq!(code, Some(3));
    assert_eq!(terminals.list("w1")[0].exit_code, Some(3));
}

#[test]
fn a_later_reader_gets_the_scrollback_first() {
    let (terminals, _project) = terminals("/bin/sh", &["-c", "printf one"]);
    let id = terminals.create("w1", None, 80, 24).expect("create").id;
    let first = read_all(&terminals, id);
    let again = read_all(&terminals, id);
    assert_eq!(first, again);
    assert!(first.0.contains("one"));
}

#[test]
fn takes_input_and_stops_when_closed() {
    let (terminals, _project) = terminals("/bin/cat", &[]);
    let id = terminals.create("w1", None, 80, 24).expect("create").id;
    terminals.write("w1", id, "ping\n").expect("write");
    terminals.resize("w1", id, 120, 40).expect("resize");
    let token = CancellationToken::new();
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let stopper = token.clone();
    let code = terminals
        .attach("w1", id, &token, &mut |bytes| {
            seen.extend(bytes);
            if String::from_utf8_lossy(&seen).matches("ping").count() >= 2
                || Instant::now() > deadline
            {
                stopper.cancel();
            }
        })
        .expect("attach");
    // The terminal echoes what was typed, then cat prints it.
    assert_eq!(code, None);
    assert!(String::from_utf8_lossy(&seen).matches("ping").count() >= 2);
    terminals.close("w1", id).expect("close");
    assert!(terminals.list("w1").is_empty());
    let error = terminals.write("w1", id, "x").expect_err("closed");
    assert_eq!(error.code(), "terminal.unknown");
}

#[test]
fn terminals_belong_to_their_window() {
    let (terminals, _project) = terminals("/bin/cat", &[]);
    let id = terminals.create("w1", None, 80, 24).expect("create").id;
    assert!(terminals.list("w2").is_empty());
    let error = terminals.write("w2", id, "x").expect_err("other window");
    assert_eq!(error.code(), "terminal.unknown");
    terminals.window_closed("w1");
    assert!(terminals.list("w1").is_empty());
}

#[test]
fn a_missing_program_cannot_start() {
    let (terminals, _project) = terminals("/no/such/shell", &[]);
    let error = terminals.create("w1", None, 80, 24).expect_err("missing");
    assert_eq!(error.code(), "terminal.spawn-failed");
}

#[test]
fn the_scrollback_keeps_the_latest_output() {
    let (terminals, _project) = terminals(
        "/bin/sh",
        &[
            "-c",
            "i=0; while [ $i -lt 9000 ]; do printf '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcde\\n'; i=$((i+1)); done; printf END",
        ],
    );
    let id = terminals.create("w1", None, 80, 24).expect("create").id;
    // Wait for the shell to end before reading, so only the scrollback is left.
    let deadline = Instant::now() + Duration::from_secs(20);
    while terminals.list("w1")[0].exit_code.is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let (text, code) = read_all(&terminals, id);
    assert_eq!(code, Some(0));
    assert!(text.len() <= SCROLLBACK_BYTES);
    assert!(
        text.ends_with("END"),
        "{}",
        &text[text.len().saturating_sub(40)..]
    );
}

#[test]
fn there_is_a_default_shell() {
    let command = ShellCommand::user_default();
    assert!(!command.program.is_empty());
}
