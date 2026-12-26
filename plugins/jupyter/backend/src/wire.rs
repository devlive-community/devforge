//! The little of ZeroMQ's protocol (ZMTP 3.0, no encryption, over TCP to this computer) that a
//! kernel's channels need: a connection greets, says what kind of socket it is, and then sends
//! and takes messages of several frames.

use std::io::{self, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const MORE: u8 = 1;
const LONG: u8 = 2;
const COMMAND: u8 = 4;
/// Larger frames are no kernel's.
const LARGEST: u64 = 1 << 30;
const CONNECT: Duration = Duration::from_secs(2);

/// The part that takes messages; one thread's.
#[derive(Debug)]
pub struct Reader(BufReader<TcpStream>);

/// The part that sends them.
#[derive(Debug)]
pub struct Writer(TcpStream);

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn put(out: &mut Vec<u8>, flags: u8, body: &[u8]) {
    match u8::try_from(body.len()) {
        Ok(size) => out.extend([flags, size]),
        Err(_) => {
            out.push(flags | LONG);
            out.extend((body.len() as u64).to_be_bytes());
        }
    }
    out.extend(body);
}

fn frame(from: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut flags = [0];
    from.read_exact(&mut flags)?;
    let size = if flags[0] & LONG == 0 {
        let mut size = [0];
        from.read_exact(&mut size)?;
        u64::from(size[0])
    } else {
        let mut size = [0; 8];
        from.read_exact(&mut size)?;
        u64::from_be_bytes(size)
    };
    if size > LARGEST {
        return Err(invalid("a frame is too large"));
    }
    let mut body = Vec::new();
    from.take(size).read_to_end(&mut body)?;
    if body.len() as u64 != size {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok((flags[0], body))
}

/// What a connection says first: the protocol's version and that nothing is encrypted.
pub(crate) fn greeting() -> [u8; 64] {
    let mut greeting = [0; 64];
    greeting[0] = 0xff;
    greeting[9] = 0x7f;
    greeting[10] = 3;
    greeting[12..16].copy_from_slice(b"NULL");
    greeting
}

/// Exchanges greetings on `stream`, as a socket of `kind`.
pub(crate) fn shake(stream: TcpStream, kind: &str, identity: &str) -> io::Result<(Reader, Writer)> {
    let mut writer = Writer(stream.try_clone()?);
    let mut reader = Reader(BufReader::new(stream));
    writer.0.write_all(&greeting())?;
    let mut theirs = [0; 64];
    reader.0.read_exact(&mut theirs)?;
    if theirs[0] != 0xff || theirs[10] < 3 || !theirs[12..].starts_with(b"NULL\0") {
        return Err(invalid("not a kernel's port"));
    }
    let mut ready = b"\x05READY".to_vec();
    for (name, value) in [("Socket-Type", kind), ("Identity", identity)] {
        ready.push(name.len() as u8);
        ready.extend(name.as_bytes());
        ready.extend((value.len() as u32).to_be_bytes());
        ready.extend(value.as_bytes());
    }
    let mut out = Vec::new();
    put(&mut out, COMMAND, &ready);
    writer.0.write_all(&out)?;
    let (flags, body) = frame(&mut reader.0)?;
    if flags & COMMAND == 0 || !body.starts_with(b"\x05READY") {
        return Err(invalid("not a kernel's port"));
    }
    Ok((reader, writer))
}

/// Connects to `port` of `ip`. The kernel's sockets tell who asks by `identity`.
pub fn connect(ip: &str, port: u16, kind: &str, identity: &str) -> io::Result<(Reader, Writer)> {
    let address = (ip, port).to_socket_addrs()?.next();
    let address = address.ok_or(io::ErrorKind::AddrNotAvailable)?;
    let stream = TcpStream::connect_timeout(&address, CONNECT)?;
    stream.set_nodelay(true)?;
    // Only while greeting: later a kernel may be quiet for hours.
    stream.set_read_timeout(Some(CONNECT))?;
    let (reader, writer) = shake(stream, kind, identity)?;
    writer.0.set_read_timeout(None)?;
    Ok((reader, writer))
}

impl Writer {
    pub fn send(&mut self, frames: &[Vec<u8>]) -> io::Result<()> {
        let mut out = Vec::new();
        for (index, body) in frames.iter().enumerate() {
            put(&mut out, u8::from(index + 1 < frames.len()) * MORE, body);
        }
        self.0.write_all(&out)
    }

    /// Asks a publishing socket for everything.
    pub fn subscribe(&mut self) -> io::Result<()> {
        self.send(&[vec![1]])
    }

    /// Ends the connection, and with it the reader's waiting.
    pub fn close(&self) {
        let _ = self.0.shutdown(std::net::Shutdown::Both);
    }
}

impl Reader {
    /// The next message; commands of the protocol itself are passed over.
    pub fn receive(&mut self) -> io::Result<Vec<Vec<u8>>> {
        let mut frames = Vec::new();
        loop {
            let (flags, body) = frame(&mut self.0)?;
            if flags & COMMAND != 0 {
                continue;
            }
            frames.push(body);
            if flags & MORE == 0 {
                return Ok(frames);
            }
        }
    }
}

#[cfg(test)]
#[path = "wire_test.rs"]
mod tests;
