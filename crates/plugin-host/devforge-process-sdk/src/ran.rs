//! A program run as the work of a task: what it prints is told line by line while it runs, so
//! that nobody wonders what an installation is doing.

use std::io::Read;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

/// How often the program is looked at when it prints nothing.
const PAUSE: Duration = Duration::from_millis(100);
/// The longest line told; what is longer is cut.
const LONGEST: usize = 2000;

/// How a program ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub status: ExitStatus,
    /// What it wrote as errors.
    pub said: String,
}

/// Tells the lines of `from`; a progress line drawn over itself counts as one each time.
fn read(mut from: impl Read, errors: bool, tell: &mpsc::Sender<(bool, String)>) {
    let mut line = Vec::new();
    let mut part = [0u8; 4096];
    let send = |line: &mut Vec<u8>| {
        let text = String::from_utf8_lossy(line).trim_end().to_string();
        line.clear();
        text.is_empty() || tell.send((errors, text)).is_ok()
    };
    while let Ok(count) = from.read(&mut part) {
        if count == 0 {
            break;
        }
        for byte in part.iter().take(count) {
            if matches!(byte, b'\n' | b'\r') {
                if !send(&mut line) {
                    return;
                }
            } else if line.len() < LONGEST {
                line.push(*byte);
            }
        }
    }
    send(&mut line);
}

pub(crate) fn run(
    command: &mut Command,
    started: impl FnOnce(Arc<Mutex<Child>>),
    say: &dyn Fn(&str),
) -> std::io::Result<Ran> {
    let words = std::iter::once(command.get_program()).chain(command.get_args());
    let shown: Vec<_> = words.map(|word| word.to_string_lossy()).collect();
    say(&format!("$ {}", shown.join(" ")));
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let (tell, told) = mpsc::channel();
    let (output, errors) = (child.stdout.take(), child.stderr.take());
    let other = tell.clone();
    let threads = [
        output.map(|from| std::thread::spawn(move || read(from, false, &tell))),
        errors.map(|from| std::thread::spawn(move || read(from, true, &other))),
    ];
    let child = Arc::new(Mutex::new(child));
    started(Arc::clone(&child));
    let mut said = String::new();
    let mut hear = |(errors, line): (bool, String)| {
        say(&line);
        if errors {
            said.push_str(&line);
            said.push('\n');
        }
    };
    let status = loop {
        if let Ok(line) = told.recv_timeout(PAUSE) {
            hear(line);
            continue;
        }
        let mut child = child.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(status) = child.try_wait()? {
            break status;
        }
        drop(child);
        // Both ends closed, but it runs on: not asked again at once.
        if threads
            .iter()
            .flatten()
            .all(std::thread::JoinHandle::is_finished)
        {
            std::thread::sleep(PAUSE);
        }
    };
    // What it started itself may keep the ends open: only what is there already.
    while let Ok(line) = told.recv_timeout(PAUSE) {
        hear(line);
    }
    Ok(Ran { status, said })
}

#[cfg(test)]
#[path = "ran_test.rs"]
mod tests;
