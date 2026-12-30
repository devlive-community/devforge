//! On Linux a command without network has a network of its own, in which even this computer is
//! out of reach, and with it the proxy that lets it out to some hosts (`ai_gateway`). What
//! still works there is a socket in the file system: the program starts itself again inside,
//! passes on what comes to a port there to that socket, and runs the command meanwhile.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Mutex, PoisonError};

/// The program's first argument when it is started for this; the socket and the command follow.
pub const FLAG: &str = "--confined-bridge";

/// What the shell says of a command that cannot be started.
const NOT_STARTED: u8 = 127;

/// Passes on what `near` and `far` say to each other until both are done.
fn pass(near: &TcpStream, far: &UnixStream) -> std::io::Result<()> {
    let (mut from, mut to) = (near.try_clone()?, far.try_clone()?);
    let sending = std::thread::spawn(move || {
        let _ = std::io::copy(&mut from, &mut to);
        let _ = to.shutdown(Shutdown::Write);
    });
    let (mut from, mut to) = (far, near);
    let _ = std::io::copy(&mut from, &mut to);
    let _ = near.shutdown(Shutdown::Write);
    let _ = sending.join();
    Ok(())
}

/// The socket, among the temporary files, that leads to `port` of this computer. One for each
/// port, for as long as the program runs; only this user may use it.
pub fn door(port: u16) -> std::io::Result<PathBuf> {
    static OPEN: Mutex<BTreeMap<u16, PathBuf>> = Mutex::new(BTreeMap::new());
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(path) = open.get(&port).filter(|path| path.exists()) {
        return Ok(path.clone());
    }
    let name = format!("devforge-{}-{port}.sock", std::process::id());
    let path = std::fs::canonicalize(std::env::temp_dir())?.join(name);
    // Of a program that had the same number before.
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            std::thread::spawn(move || {
                TcpStream::connect(("127.0.0.1", port)).and_then(|proxy| pass(&proxy, &client))
            });
        }
    });
    open.insert(port, path.clone());
    Ok(path)
}

fn run(socket: PathBuf, program: &OsStr, arguments: &[OsString]) -> std::io::Result<u8> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let socket = socket.clone();
            std::thread::spawn(move || {
                UnixStream::connect(&socket).and_then(|proxy| pass(&client, &proxy))
            });
        }
    });
    let status = Command::new(program)
        .args(arguments)
        .envs(crate::ai_gateway::variables(port))
        .status()?;
    let code = status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal));
    Ok(code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
}

/// Does its part and gives how the command ended, if the program was started for this.
pub fn main() -> Option<u8> {
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next()? != FLAG {
        return None;
    }
    let (socket, program) = (PathBuf::from(arguments.next()?), arguments.next()?);
    let rest: Vec<OsString> = arguments.collect();
    Some(run(socket, &program, &rest).unwrap_or_else(|error| {
        eprintln!("{}: {error}", program.to_string_lossy());
        NOT_STARTED
    }))
}

#[cfg(test)]
#[path = "ai_bridge_test.rs"]
mod tests;
