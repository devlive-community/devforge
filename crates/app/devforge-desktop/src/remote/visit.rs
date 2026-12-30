//! Signing in from a core on another computer: the user's browser is here, and comes back to an
//! address of this computer, while who waits for it is there. So the window waits here at the
//! port of the same number and passes on what comes to it; the browser is shown the answer from
//! there.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};

/// How long the window may take to wait at a port, and one visit in all.
const OPENS: Duration = Duration::from_secs(20);
const VISIT: Duration = Duration::from_secs(15);
const MOST: usize = 16 * 1024;
const CALLBACK: &str = "GET /callback?";

/// What the window says of the port it was asked to wait at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "is")]
pub enum Visit {
    Waiting {
        port: u16,
    },
    /// Another program here has it.
    Taken {
        port: u16,
    },
    /// The browser's request, to be answered with `id`.
    Came {
        id: u64,
        port: u16,
        request: String,
    },
}

/// What the browser is to be shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub id: u64,
    pub response: String,
}

/// What who waits at `port` of this computer answers to `request`.
fn deliver(port: u16, request: &str) -> std::io::Result<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(VISIT))?;
    stream.write_all(request.as_bytes())?;
    let mut response = String::new();
    stream.take(MOST as u64).read_to_string(&mut response)?;
    Ok(response)
}

/// The window's side, which a core alone does not have.
#[cfg(any(test, feature = "shell", feature = "headless"))]
mod window {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::{Duration, Instant};

    use super::{CALLBACK, MOST};

    /// How long a browser is waited for; who asked gives up by then.
    const PATIENCE: Duration = Duration::from_secs(300);
    const TICK: Duration = Duration::from_millis(50);

    /// The head of the request on `stream`; none for what is no request.
    pub(super) fn head(stream: &mut TcpStream) -> Option<String> {
        // One accepted from a listener that does not wait may not wait either.
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        let mut request = Vec::new();
        let mut part = [0u8; 2048];
        while !request.windows(4).any(|end| end == b"\r\n\r\n") {
            let read = stream.read(&mut part).ok()?;
            if read == 0 || request.len() > MOST {
                return None;
            }
            request.extend_from_slice(part.get(..read)?);
        }
        String::from_utf8(request).ok()
    }

    /// Waits at `listener` until a visit was answered well, `over` says so or it takes too long.
    /// Only what comes back from a sign-in is passed on.
    pub fn wait(
        listener: &TcpListener,
        over: impl Fn() -> bool,
        pass: impl Fn(String) -> Option<String>,
    ) {
        if listener.set_nonblocking(true).is_err() {
            return;
        }
        let began = Instant::now();
        while began.elapsed() < PATIENCE && !over() {
            let Ok((mut stream, _)) = listener.accept() else {
                std::thread::sleep(TICK);
                continue;
            };
            let request = head(&mut stream).filter(|request| request.starts_with(CALLBACK));
            let response = request.and_then(&pass);
            let done = response
                .as_ref()
                .is_some_and(|response| response.starts_with("HTTP/1.1 200"));
            let nothing =
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let response = response.as_deref().unwrap_or(nothing);
            let _ = stream.write_all(response.as_bytes());
            if done {
                return;
            }
        }
    }
}
#[cfg(any(test, feature = "shell", feature = "headless"))]
pub use window::wait;

/// The port the core waits at for the user's browser: one sign-in at a time.
#[derive(Debug, Default)]
pub struct Door(Mutex<Option<(u16, mpsc::Sender<bool>)>>);

impl Door {
    fn lock(&self) -> MutexGuard<'_, Option<(u16, mpsc::Sender<bool>)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Has the window wait at `port`, which `ask` asks it to.
    /// Errors: `mcp.sign-in-port` (`port`), and those of `ask`.
    pub fn open(&self, port: u16, ask: impl FnOnce() -> Result<()>) -> Result<()> {
        let (tell, told) = mpsc::channel();
        *self.lock() = Some((port, tell));
        ask()?;
        if told.recv_timeout(OPENS) == Ok(true) {
            return Ok(());
        }
        *self.lock() = None;
        Err(Error::new("mcp.sign-in-port").with("port", i64::from(port)))
    }

    /// Hears the window; what to answer it, if anything. Nothing but the open port is reached.
    pub fn hear(&self, visit: Visit) -> Option<Answer> {
        let known = |port: u16| {
            let open = self.lock();
            open.as_ref()
                .filter(|(own, _)| *own == port)
                .map(|(_, tell)| tell.clone())
        };
        match visit {
            Visit::Waiting { port } => {
                let _ = known(port)?.send(true);
                None
            }
            Visit::Taken { port } => {
                let _ = known(port)?.send(false);
                None
            }
            Visit::Came { id, port, request } => {
                let callback = known(port).is_some() && request.starts_with(CALLBACK);
                let response = callback.then(|| deliver(port, &request).ok()).flatten();
                Some(Answer {
                    id,
                    response: response.unwrap_or_default(),
                })
            }
        }
    }
}

#[cfg(test)]
#[path = "visit_test.rs"]
mod tests;
