//! LLDB's debug adapter, `lldb-dap`, for a program that is built first.
//!
//! The IDE says what is debugged before the plugin's program has built it, and connects when that
//! writes [`ready`]. [`serve`] then passes on what the IDE and the adapter say to each other,
//! with where the built program is put into the request to launch it. What the program writes
//! can be taken out on the way, to follow the tests it runs.

use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use devforge_base::{Error, Result};
use devforge_dap_bridge::wire::{read_message, write_message};
use serde_json::{Value, json};

use crate::programs::{self, Variable};

/// Seconds a build may take before the IDE gives up on debugging: it ends sooner when the build
/// fails or is stopped.
pub const BUILD_SECONDS: u64 = 2 * 60 * 60;

/// What is debugged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Debugged {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Variables of its environment, besides those there are.
    pub env: Vec<(String, String)>,
    /// Commands LLDB runs first.
    pub commands: Vec<String>,
}

/// Takes what the program writes.
pub type Written<'a> = dyn FnMut(&str) + 'a;

/// The `lldb-dap` to use: `chosen` in the settings, on the `PATH`, of Xcode, or where installers
/// put it.
pub fn find(chosen: &str, variable: &Variable<'_>) -> Result<PathBuf> {
    if let Some(found) = programs::find("lldb-dap", chosen, &[], variable)? {
        return Ok(found);
    }
    if let Some(path) = programs::of_xcode("lldb-dap") {
        return Ok(path);
    }
    programs::find("lldb-dap", "", &programs::llvm_folders(), variable)?
        .ok_or_else(|| Error::new("native.lldb-missing"))
}

/// Every `lldb-dap` of this computer, in the order [`find`] looks for one.
pub fn all(variable: &Variable<'_>) -> Vec<PathBuf> {
    let mut found = programs::all("lldb-dap", &[], variable);
    found.extend(programs::of_xcode("lldb-dap"));
    found.extend(programs::all(
        "lldb-dap",
        &programs::llvm_folders(),
        variable,
    ));
    let mut seen = std::collections::BTreeSet::new();
    found.retain(|path| seen.insert(path.clone()));
    found
}

/// A port nobody listens on.
pub fn free_port() -> Result<u16> {
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|e| Error::new("native.io").with("reason", e.to_string()))
}

/// What is written once the IDE can connect.
pub fn ready(port: u16) -> String {
    format!("Debugger listening on 127.0.0.1:{port}")
}

/// The answer to `debug`: `launch` runs this plugin's program, which builds and then [`serve`]s
/// on `port`.
pub fn answer(port: u16, launch: &Value) -> Value {
    json!({
        "request": "launch",
        "arguments": { "port": port },
        "launch": launch,
        "waitFor": ready(port),
        "waitSeconds": BUILD_SECONDS,
    })
}

/// The answer to `adapter`, of the `arguments` that [`answer`] gave.
pub fn reached(arguments: &Value) -> Value {
    json!({ "host": "127.0.0.1", "port": arguments["port"] })
}

fn told(debugged: &Debugged, mut message: Value) -> Value {
    if message["type"] == "request" && message["command"] == "launch" {
        message["arguments"] = json!({
            "program": debugged.program,
            "args": debugged.args,
            "cwd": debugged.cwd,
            "initCommands": debugged.commands,
        });
    }
    message
}

/// Passes on what the adapter says until the program or it ends; how the program ended, if it was told.
fn hear(
    mut adapter: impl BufRead,
    mut ide: impl Write,
    mut written: Option<&mut Written<'_>>,
) -> Option<i64> {
    let mut code = None;
    while let Ok(Some(message)) = read_message(&mut adapter) {
        let body = &message["body"];
        if message["event"] == "exited" {
            code = body["exitCode"].as_i64();
        }
        if message["event"] == "output"
            && matches!(body["category"].as_str(), Some("stdout" | "stderr"))
            && let Some(written) = written.as_mut()
        {
            written(body["output"].as_str().unwrap_or_default());
            continue;
        }
        // After the end the adapter would wait to be asked more.
        if write_message(&mut ide, &message).is_err() || message["event"] == "terminated" {
            break;
        }
    }
    code
}

/// Debugs `debugged` with the adapter at `lldb` for the IDE, which connects to `port`; the exit
/// code of the program. `written` takes what it writes, which the IDE is not told then.
pub fn serve(
    port: u16,
    lldb: &Path,
    debugged: &Debugged,
    written: Option<&mut Written<'_>>,
) -> std::io::Result<i32> {
    let mut adapter = Command::new(lldb);
    adapter.envs(debugged.env.iter().cloned());
    let debugged = debugged.clone();
    serve_with(
        port,
        adapter,
        move |message| told(&debugged, message),
        written,
    )
}

/// Has the debug `adapter`, a program that speaks through its standard streams, work for the IDE,
/// which connects to `port`; the exit code of the program. `told` puts what is known by now into
/// what the IDE asks. `written` takes what the program writes, which the IDE is not told then.
pub fn serve_with(
    port: u16,
    mut adapter: Command,
    told: impl Fn(Value) -> Value + Send + 'static,
    written: Option<&mut Written<'_>>,
) -> std::io::Result<i32> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    println!("{}", ready(port));
    let (ide, _) = listener.accept()?;
    let mut adapter = adapter
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let (Some(mut to), Some(from)) = (adapter.stdin.take(), adapter.stdout.take()) else {
        return Err(std::io::Error::other("the debugger has no streams"));
    };
    let asked = ide.try_clone()?;
    std::thread::spawn(move || {
        let mut asked = BufReader::new(asked);
        while let Ok(Some(message)) = read_message(&mut asked) {
            if write_message(&mut to, &told(message)).is_err() {
                break;
            }
        }
        // The adapter ends when nobody asks it any more.
        drop(to);
    });
    let code = hear(BufReader::new(from), &ide, written);
    close(&ide);
    let status = adapter.wait()?;
    let code = code.or_else(|| status.code().map(i64::from)).unwrap_or(1);
    Ok(i32::try_from(code).unwrap_or(1))
}

fn close(ide: &TcpStream) {
    // The IDE may have closed it already.
    let _ = ide.shutdown(Shutdown::Both);
}

#[cfg(test)]
#[path = "lldb_test.rs"]
mod tests;
