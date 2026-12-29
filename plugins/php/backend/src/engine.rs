//! One PHP script under Xdebug: a connection of the DBGp protocol, which Xdebug opens to whoever
//! debugs. A command is a line that ends with a zero byte, an answer XML with its length before it.
//! A script hears nothing while it runs.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::xml::{self, Element};

/// How long a script that has stopped may take to answer; it may run code of the user's for it.
const PATIENCE: Duration = Duration::from_secs(60);
/// The longest answer that is taken.
const LONGEST: usize = 256 << 20;

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a script says without having been asked just now.
#[derive(Debug)]
pub enum Told {
    /// It was going on and stopped, or ended.
    Stopped(Element),
    /// Xdebug found the line of a breakpoint.
    Resolved(Element),
}

#[derive(Debug, Default)]
struct Waiting {
    last: u64,
    ended: bool,
    answers: HashMap<u64, Sender<Element>>,
}

#[derive(Debug)]
pub struct Engine {
    stream: Mutex<TcpStream>,
    waiting: Mutex<Waiting>,
}

/// The next packet: its length, a zero, that many bytes, a zero.
fn packet(from: &mut impl BufRead) -> Option<Element> {
    let mut length = Vec::new();
    from.take(20).read_until(0, &mut length).ok()?;
    let length = std::str::from_utf8(length.strip_suffix(&[0])?).ok()?;
    let length: usize = length.parse().ok().filter(|length| *length <= LONGEST)?;
    let mut text = vec![0; length + 1];
    from.read_exact(&mut text).ok()?;
    text.pop();
    xml::read(&String::from_utf8_lossy(&text))
}

/// `text` as an argument of a command.
pub fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The address Xdebug has for the file at `path`.
pub fn address(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from(if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~:".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The file at `address`; `None` for code that is in none.
pub fn path(address: &str) -> Option<PathBuf> {
    let inner = address.strip_prefix("file://")?;
    let mut bytes = Vec::new();
    let mut rest = inner.as_bytes();
    while let Some((byte, after)) = rest.split_first() {
        let code = after
            .get(..2)
            .filter(|_| *byte == b'%')
            .and_then(|code| std::str::from_utf8(code).ok())
            .and_then(|code| u8::from_str_radix(code, 16).ok());
        bytes.push(code.unwrap_or(*byte));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    let path = String::from_utf8_lossy(&bytes).into_owned();
    // `/C:/work` on Windows.
    let drive = path.as_bytes().get(2) == Some(&b':') && path.starts_with('/');
    Some(PathBuf::from(if drive { &path[1..] } else { &path }))
}

impl Engine {
    /// The script at the other end of `stream`: what it is, and what it tells from now on.
    pub fn new(stream: TcpStream) -> Result<(std::sync::Arc<Self>, Element, Receiver<Told>)> {
        stream.set_nodelay(true)?;
        let mut from = BufReader::new(stream.try_clone()?);
        let init = packet(&mut from)
            .filter(|init| init.name == "init")
            .ok_or_else(|| Error::new(ErrorKind::InvalidData, "not Xdebug"))?;
        let engine = std::sync::Arc::new(Self {
            stream: Mutex::new(stream),
            waiting: Mutex::default(),
        });
        let (tell, told) = channel();
        let hears = std::sync::Arc::clone(&engine);
        std::thread::spawn(move || {
            while let Some(packet) = packet(&mut from) {
                hears.heard(packet, &tell);
            }
            // Nobody waits for an answer that cannot come any more.
            let mut waiting = lock(&hears.waiting);
            waiting.ended = true;
            waiting.answers.clear();
        });
        Ok((engine, init, told))
    }

    fn heard(&self, packet: Element, tell: &Sender<Told>) {
        let _ = match packet.name.as_str() {
            "notify" => tell.send(Told::Resolved(packet)),
            "response" => {
                let id = packet.value("transaction_id").parse().unwrap_or(0);
                match lock(&self.waiting).answers.remove(&id) {
                    Some(asked) => {
                        let _ = asked.send(packet);
                        Ok(())
                    }
                    None => tell.send(Told::Stopped(packet)),
                }
            }
            _ => Ok(()),
        };
    }

    fn write(&self, name: &str, id: u64, rest: &str, data: Option<&str>) -> Result<()> {
        let mut line = format!("{name} -i {id}");
        if !rest.is_empty() {
            line.push(' ');
            line.push_str(rest);
        }
        if let Some(data) = data {
            line.push_str(" -- ");
            line.push_str(&xml::encoded(data));
        }
        line.push('\0');
        lock(&self.stream).write_all(line.as_bytes())
    }

    /// Goes on by `run`, `step_into`, `step_over` or `step_out`; it tells when it stops.
    pub fn go(&self, how: &str) -> Result<()> {
        let id = {
            let mut waiting = lock(&self.waiting);
            waiting.last += 1;
            waiting.last
        };
        self.write(how, id, "", None)
    }

    /// Asks a script that has stopped; `Err` is what it says is wrong.
    pub fn ask(
        &self,
        name: &str,
        rest: &str,
        data: Option<&str>,
    ) -> std::result::Result<Element, String> {
        let (answer, answered) = channel();
        let id = {
            let mut waiting = lock(&self.waiting);
            if waiting.ended {
                return Err("The script has ended.".into());
            }
            waiting.last += 1;
            let id = waiting.last;
            waiting.answers.insert(id, answer);
            id
        };
        self.write(name, id, rest, data)
            .map_err(|e| e.to_string())?;
        let answer = answered
            .recv_timeout(PATIENCE)
            .map_err(|_| "The script does not answer.".to_string())?;
        match answer.child("error") {
            Some(error) => {
                let message = error.child("message").map(Element::content);
                Err(message.unwrap_or_else(|| format!("Xdebug: {}", error.value("code"))))
            }
            None => Ok(answer),
        }
    }
}

#[cfg(test)]
#[path = "engine_test.rs"]
mod tests;
