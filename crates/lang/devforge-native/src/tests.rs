//! Telling the IDE's test tree about tests, a line of [`MARKER`] and JSON for each event.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// What starts an event line.
pub const MARKER: &str = "##devforge-test ";
/// How much of what a test wrote is kept to tell why it failed.
pub const KEPT: usize = 256 * 1024;

/// How a test ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Passed,
    Failed,
    Skipped,
}

impl Ended {
    fn name(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }
}

/// Writes events, and what the console shows between them.
#[derive(Debug)]
pub struct Tree<W> {
    out: W,
}

impl<W: Write> Tree<W> {
    pub fn new(out: W) -> Self {
        Self { out }
    }

    /// The IDE may be gone: nothing is left to tell then.
    fn write(&mut self, text: &str) {
        let _ = self.out.write_all(text.as_bytes());
        let _ = self.out.flush();
    }

    pub fn show(&mut self, line: &str) {
        self.write(&format!("{line}\n"));
    }

    fn tell(&mut self, event: &Value) {
        self.write(&format!("{MARKER}{event}\n"));
    }

    pub fn suite(&mut self, id: &str, name: &str, location: &Value) {
        self.tell(&json!({
            "event": "started", "id": id, "name": name, "kind": "suite", "location": location,
        }));
    }

    pub fn test(&mut self, id: &str, parent: Option<&str>, name: &str, location: &Value) {
        self.tell(&json!({
            "event": "started", "id": id, "parent": parent, "name": name, "kind": "test",
            "location": location,
        }));
    }

    pub fn end(&mut self, id: &str, ended: Ended, millis: Option<u64>) {
        self.tell(&json!({
            "event": "finished", "id": id, "status": ended.name(), "millis": millis,
        }));
    }

    /// A test did not pass, which `message` says in a line and `trace` in full.
    pub fn end_with(
        &mut self,
        id: &str,
        ended: Ended,
        millis: Option<u64>,
        message: Option<&str>,
        trace: &str,
    ) {
        self.tell(&json!({
            "event": "finished", "id": id, "status": ended.name(), "millis": millis,
            "message": message, "trace": Some(trace).filter(|trace| !trace.is_empty()),
        }));
    }
}

/// Takes output as it comes, in parts that may end anywhere, and gives it line by line.
#[derive(Debug, Default)]
pub struct Lines {
    held: String,
}

impl Lines {
    pub fn take(&mut self, text: &str, mut each: impl FnMut(&str)) {
        self.held.push_str(text);
        while let Some(at) = self.held.find('\n') {
            let line: String = self.held.drain(..=at).collect();
            each(line.trim_end_matches(['\n', '\r']));
        }
    }

    /// What was written after the last line's end.
    pub fn rest(&mut self, mut each: impl FnMut(&str)) {
        let rest = std::mem::take(&mut self.held);
        if !rest.is_empty() {
            each(rest.trim_end_matches('\r'));
        }
    }
}

/// `path` as the IDE knows it, whose `project` may be reached through a link.
pub fn known(project: &Path, path: &Path) -> PathBuf {
    let real =
        |path: &Path| devforge_base::path::canonical(path).unwrap_or_else(|_| path.to_path_buf());
    match real(path).strip_prefix(real(project)) {
        Ok(inner) if inner.as_os_str().is_empty() => project.to_path_buf(),
        Ok(inner) => project.join(inner),
        Err(_) => path.to_path_buf(),
    }
}

/// Adds a line to what is kept of a test's output, unless it is much already.
pub fn keep(kept: &mut String, line: &str) {
    if kept.len() + line.len() < KEPT {
        kept.push_str(line);
        kept.push('\n');
    }
}

#[cfg(test)]
#[path = "tests_test.rs"]
mod unit;
