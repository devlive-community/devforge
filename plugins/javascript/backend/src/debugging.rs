//! Debugging what Node.js runs: the program waits for a debugger on a local port, and
//! `debugger.mjs`, run by Node.js too, is the debug adapter between its inspector and the IDE.

use std::net::TcpListener;
use std::path::Path;
use std::process::Command;

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use devforge_node::node::Find;

use crate::run::found;
use crate::testing::keep;

const ADAPTER: &str = include_str!("debugger.mjs");
/// What Node.js writes once a debugger can come.
const READY: &str = "Debugger listening on";
/// Node.js has the WebSocket the adapter needs since then.
const OLDEST: u32 = 22;

/// The major version in what `node --version` writes.
fn major(version: &str) -> Option<u32> {
    let digits = version.trim().strip_prefix('v')?.split('.').next()?;
    digits.parse().ok()
}

fn check_version(node: &Path) -> Result<()> {
    let failed = |e: std::io::Error| Error::new("javascript.io").with("reason", e.to_string());
    let output = Command::new(node)
        .arg("--version")
        .output()
        .map_err(failed)?;
    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    match major(&version) {
        Some(major) if major < OLDEST => {
            Err(Error::new("javascript.node-old").with("version", version))
        }
        _ => Ok(()),
    }
}

/// How the IDE debugs what `launch` runs with Node.js.
pub fn answer(project: &Path, mut launch: Value) -> Result<Value> {
    check_version(Path::new(launch["command"].as_str().unwrap_or("node")))?;
    let port = TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map_err(|e| Error::new("javascript.io").with("reason", e.to_string()))?
        .port();
    let inspect = format!("--inspect-brk=127.0.0.1:{port}");
    // Vitest runs tests in a process of their own, which it has wait itself.
    let vitest = launch["env"]["DEVFORGE_TESTS"] == "vitest";
    if let Some(args) = launch["args"].as_array_mut() {
        args.insert(if vitest { 2 } else { 0 }, json!(inspect));
    }
    Ok(json!({
        "request": "attach",
        "arguments": { "port": port, "root": project },
        "launch": launch,
        "waitFor": READY,
    }))
}

/// How the IDE starts the debug adapter.
pub fn adapter(data: &Path, find: &Find<'_>) -> Result<Value> {
    let program = keep(data, "debugger.mjs", ADAPTER)?;
    Ok(json!({ "command": found(find, "node")?, "args": [program] }))
}

#[cfg(test)]
#[path = "debugging_test.rs"]
mod tests;
