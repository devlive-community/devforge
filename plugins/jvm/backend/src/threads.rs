//! What the threads of a running JVM do, as the JDK's `jcmd` tells.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

/// How long a JVM may take to answer: a busy one stops its threads first.
const PATIENCE: Duration = Duration::from_secs(15);

/// How `jcmd` begins what it says of threads that wait for each other.
const DEADLOCK: &str = "Found one Java-level deadlock:";

#[derive(Debug, Deserialize)]
pub struct Args {
    pub pid: u32,
    /// The `java` it was started with.
    #[serde(default)]
    pub program: PathBuf,
}

/// The `jcmd` beside `java`, or else beside the one `other` finds.
pub fn jcmd(java: &Path, other: impl FnOnce() -> Option<PathBuf>) -> Result<PathBuf> {
    let beside = |java: &Path| {
        // `java` may be a link into the JDK, where its other tools are.
        let real = java.canonicalize().unwrap_or_else(|_| java.to_path_buf());
        let name = if cfg!(windows) { "jcmd.exe" } else { "jcmd" };
        [java.with_file_name(name), real.with_file_name(name)]
            .into_iter()
            .find(|path| path.is_absolute() && path.is_file())
    };
    beside(java)
        .or_else(|| other().and_then(|java| beside(&java)))
        .ok_or_else(|| Error::new("run.threads.no-jdk"))
}

/// The threads of the JVM `pid`: `{text, deadlock}`.
pub fn dump(jcmd: &Path, pid: u32) -> Result<Value> {
    let failed = |reason: String| Error::new("run.threads.failed").with("reason", reason);
    let mut child = Command::new(jcmd)
        .args([&pid.to_string(), "Thread.print", "-l"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| failed(e.to_string()))?;
    // Read as it comes: a full pipe would stop it.
    let reader = |stream: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut stream) = stream {
                let _ = stream.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let out = reader(child.stdout.take().map(|s| Box::new(s) as _));
    let err = reader(child.stderr.take().map(|s| Box::new(s) as _));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| failed(e.to_string()))? {
            break status;
        }
        if started.elapsed() > PATIENCE {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::new("run.threads.no-answer"));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let (out, err) = (
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default(),
    );
    if status.success() {
        return Ok(answer(&out, pid));
    }
    let reason = err.lines().chain(out.lines()).map(str::trim);
    let reason = reason
        .filter(|line| !line.is_empty() && *line != format!("{pid}:"))
        .find(|line| !line.starts_with("Picked up "))
        .unwrap_or_default();
    Err(failed(reason.to_string()))
}

/// What `jcmd` wrote, with the deadlock, which it tells of last, apart.
pub fn answer(output: &str, pid: u32) -> Value {
    let output = output.replace("\r\n", "\n");
    let text = output.strip_prefix(&format!("{pid}:\n")).unwrap_or(&output);
    let (text, deadlock) = match text.find(DEADLOCK) {
        Some(at) => (&text[..at], Some(text[at..].trim())),
        None => (text, None),
    };
    json!({ "text": text.trim(), "deadlock": deadlock })
}

#[cfg(test)]
#[path = "threads_test.rs"]
mod tests;
