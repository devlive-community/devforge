//! Debugging what Lua runs. `debugger.lua` runs in the program, before it; it stops it and looks
//! into it. This program is what is between it and the IDE, started once more for each part:
//!
//! - [`hear`] listens on a local port and writes what the IDE says for the program to read;
//! - [`tell`] sends what the program writes to that port;
//! - [`adapt`] is the debug adapter, which reaches the port when the IDE attaches, and tells which
//!   commands there are.
//!
//! While the program runs it hears nothing, but looks into a file now and then whose number says
//! how many changes there are.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use devforge_native::line_adapter::adapt;
use devforge_native::lldb::{free_port, ready};
use serde_json::{Value, json};

use crate::read;

const PROGRAM: &str = include_str!("debugger.lua");
pub const HEAR: &str = "--debug-hear";
pub const TELL: &str = "--debug-tell";
pub const ADAPT: &str = "--debug-adapter";
/// What Lua runs first; one of its own version comes before the other.
const INITS: [&str; 5] = [
    "LUA_INIT_5_5",
    "LUA_INIT_5_4",
    "LUA_INIT_5_3",
    "LUA_INIT_5_2",
    "LUA_INIT",
];

fn io(error: &std::io::Error) -> Error {
    Error::new("lua.io").with("reason", error.to_string())
}

/// The file that says a program may be debugged. The first Lua takes it, by renaming it to what
/// [`taken`] says; another that the debugged one starts runs without a debugger.
fn flag(data: &Path, port: u16) -> PathBuf {
    data.join(format!("debug-{port}"))
}

fn taken(flag: &Path) -> PathBuf {
    flag.with_extension("on")
}

/// How the IDE debugs what `launch` runs; `data` is a folder of the plugin.
pub fn answer(mut launch: Value, data: &Path) -> Result<Value> {
    std::fs::create_dir_all(data).map_err(|e| io(&e))?;
    let program = data.join("debugger.lua");
    if std::fs::read_to_string(&program).ok().as_deref() != Some(PROGRAM) {
        std::fs::write(&program, PROGRAM).map_err(|e| io(&e))?;
    }
    let port = free_port()?;
    let flag = flag(data, port);
    std::fs::write(&flag, "0\n").map_err(|e| io(&e))?;
    let folder = launch["cwd"].clone();
    let own: Vec<(&str, String)> = INITS
        .iter()
        .filter_map(|name| {
            let given = launch["env"][name].as_str().map(String::from);
            Some((*name, given.or_else(|| std::env::var(name).ok())?))
        })
        .collect();
    let helper = std::env::current_exe().map_err(|e| io(&e))?;
    let env = &mut launch["env"];
    for name in own.iter().map(|(name, _)| *name).chain(["LUA_INIT"]) {
        env[name] = json!(format!("@{}", program.display()));
    }
    env["DEVFORGE_LUA_PORT"] = json!(port.to_string());
    env["DEVFORGE_LUA_HELPER"] = json!(helper);
    env["DEVFORGE_LUA_FLAG"] = json!(flag);
    env["DEVFORGE_LUA_FOLDER"] = folder;
    if let Some((_, own)) = own.into_iter().next() {
        env["DEVFORGE_LUA_INIT"] = json!(own);
    }
    Ok(json!({
        "request": "attach",
        "arguments": { "port": port, "flag": taken(&flag) },
        "launch": launch,
        "waitFor": ready(port),
    }))
}

/// How the IDE starts the debug adapter.
pub fn adapter() -> Result<Value> {
    let program = std::env::current_exe().map_err(|e| io(&e))?;
    Ok(json!({ "command": program, "args": [ADAPT] }))
}

/// Runs the part of the debugger `args` name; false when they name none.
pub fn part(args: &[String]) -> Result<bool> {
    let port = || args.get(1).and_then(|port| port.parse().ok()).unwrap_or(0);
    match args.first().map(String::as_str) {
        Some(HEAR) => hear(port()),
        Some(TELL) => tell(port()),
        Some(ADAPT) => {
            adapt(std::io::stdin().lock(), std::io::stdout(), &code_line);
            Ok(())
        }
        _ => return Ok(false),
    }?;
    Ok(true)
}

/// Copies line by line, each at once.
fn pass(from: impl Read, mut to: impl Write) {
    let mut from = BufReader::new(from);
    let mut line = Vec::new();
    while matches!(from.read_until(b'\n', &mut line), Ok(count) if count > 0) {
        if to.write_all(&line).and_then(|()| to.flush()).is_err() {
            break;
        }
        line.clear();
    }
}

/// Listens on `port` for the program's [`tell`] and for the IDE, and writes what the IDE says.
/// Ends when either of them does.
fn hear(port: u16) -> Result<()> {
    let flag = PathBuf::from(std::env::var_os("DEVFORGE_LUA_FLAG").unwrap_or_default());
    if std::fs::rename(&flag, taken(&flag)).is_err() {
        return Ok(());
    }
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| io(&e))?;
    let mut out = std::io::stdout();
    writeln!(out, "ready")
        .and_then(|()| out.flush())
        .map_err(|e| io(&e))?;
    let (mut program, mut ide) = (None, None);
    while program.is_none() || ide.is_none() {
        let (mut stream, _) = listener.accept().map_err(|e| io(&e))?;
        let _ = stream.set_nodelay(true);
        let mut who = [0];
        match stream.read_exact(&mut who).map(|()| who[0]) {
            Ok(b'p') => program = Some(stream),
            Ok(b'i') => ide = Some(stream),
            _ => {}
        }
    }
    let (Some(program), Some(ide)) = (program, ide) else {
        return Ok(());
    };
    let copy = |stream: &TcpStream| stream.try_clone().map_err(|e| io(&e));
    let (to_ide, told) = (copy(&ide)?, copy(&program)?);
    std::thread::spawn(move || {
        pass(told, &to_ide);
        let _ = to_ide.shutdown(Shutdown::Both);
    });
    pass(ide, out);
    Ok(())
}

/// Sends what the program writes to `port`.
fn tell(port: u16) -> Result<()> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| io(&e))?;
    let _ = stream.set_nodelay(true);
    stream.write_all(b"p").map_err(|e| io(&e))?;
    pass(std::io::stdin().lock(), &stream);
    let _ = stream.shutdown(Shutdown::Both);
    Ok(())
}

/// The line from `line` on (both from 1) that Lua runs something of: a breakpoint on a comment, an
/// empty line, or what only closes a block would never be met.
fn code_line(path: &Path, text: &str, line: usize) -> Option<usize> {
    let file = read::read(path, text);
    // Of each block around: whether it is a function, whose end is where it returns.
    let mut blocks = Vec::new();
    for at in 0..file.tokens.len() {
        let runs = match file.at(at) {
            "function" => {
                blocks.push(true);
                true
            }
            "if" | "do" | "repeat" => {
                blocks.push(false);
                file.at(at) == "if"
            }
            "end" => blocks.pop().unwrap_or(false),
            "until" => {
                blocks.pop();
                true
            }
            "else" | "then" | ")" | "}" | "(" | "{" | "," | ";" => false,
            _ => true,
        };
        let found = text[..file.span(at).start].matches('\n').count() + 1;
        if runs && found >= line {
            return Some(found);
        }
    }
    None
}

#[cfg(test)]
#[path = "debugging_test.rs"]
mod tests;
