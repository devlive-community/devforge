use std::process::Command;
use std::sync::Mutex;

use super::run;

fn script(text: &str) -> Command {
    let mut command = if cfg!(windows) {
        Command::new("cmd")
    } else {
        Command::new("sh")
    };
    command.args([if cfg!(windows) { "/C" } else { "-c" }, text]);
    command
}

#[test]
fn what_a_program_prints_is_told_and_its_errors_are_kept() {
    let lines = Mutex::new(Vec::new());
    let say = |line: &str| lines.lock().expect("lines").push(line.trim().to_string());
    let ran = run(&mut script("echo one&& echo two>&2&& exit 3"), |_| {}, &say).expect("run");
    assert_eq!(ran.status.code(), Some(3));
    assert_eq!(ran.said.trim(), "two");
    let lines = lines.into_inner().expect("lines");
    assert!(lines[0].starts_with("$ "), "{lines:?}");
    assert!(
        lines.contains(&"one".into()) && lines.contains(&"two".into()),
        "{lines:?}"
    );
}

#[test]
fn a_killed_program_ends_the_wait() {
    let sleeping = if cfg!(windows) {
        "ping -n 30 127.0.0.1"
    } else {
        "exec sleep 30"
    };
    let began = std::time::Instant::now();
    let stop = |child: std::sync::Arc<Mutex<std::process::Child>>| {
        child.lock().expect("child").kill().expect("kill");
    };
    let ran = run(&mut script(sleeping), stop, &|_| {}).expect("run");
    assert!(!ran.status.success());
    assert!(began.elapsed().as_secs() < 20);
}
