//! The way out of confined commands that may reach some hosts only: an HTTP proxy on this
//! computer, the one address outside the project such a command can use. It passes on what goes
//! to an allowed host and refuses the rest; what is sent through it is not looked at.
//!
//! One is opened for each list of hosts, and stays for as long as the program runs.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use devforge_base::{Error, Result};

/// The most a request's head may take.
const HEAD_LIMIT: usize = 64 * 1024;
const HEAD_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Whether `host` is one of `allowed`: a name as it is, or `*.name` for all below it.
pub fn allows(allowed: &[String], host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    allowed.iter().any(|one| {
        let one = one.trim().to_ascii_lowercase();
        match one.strip_prefix("*.") {
            Some(parent) => host
                .strip_suffix(parent)
                .is_some_and(|rest| rest.len() > 1 && rest.ends_with('.')),
            None => host == one,
        }
    })
}

/// The port of the proxy that lets through to `allowed`. Errors: `ai.sandbox-unavailable`.
pub fn port(allowed: &[String]) -> Result<u16> {
    static OPEN: Mutex<BTreeMap<Vec<String>, u16>> = Mutex::new(BTreeMap::new());
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(port) = open.get(allowed) {
        return Ok(*port);
    }
    let unavailable = |error: std::io::Error| {
        tracing::warn!(%error, "the way out of confined commands cannot be opened");
        Error::new("ai.sandbox-unavailable")
    };
    let listener = TcpListener::bind("127.0.0.1:0").map_err(unavailable)?;
    let port = listener.local_addr().map_err(unavailable)?.port();
    let hosts = allowed.to_vec();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let hosts = hosts.clone();
            std::thread::spawn(move || {
                if let Err(error) = serve(client, &hosts) {
                    tracing::debug!(%error, "a confined command's connection ended");
                }
            });
        }
    });
    open.insert(allowed.to_vec(), port);
    Ok(port)
}

/// Where a request goes, and what is sent there first.
struct Way {
    host: String,
    port: u16,
    /// Empty for a tunnel (`CONNECT`).
    first: Vec<u8>,
}

/// `host:port` or `[address]:port` in parts.
fn parts(place: &str, port: u16) -> Option<(String, u16)> {
    let (host, given) = match place.strip_prefix('[') {
        Some(rest) => {
            let (host, after) = rest.split_once(']')?;
            (host, after.strip_prefix(':'))
        }
        None => match place.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (place, None),
        },
    };
    let port = given.map_or(Some(port), |given| given.parse().ok())?;
    (!host.is_empty()).then(|| (host.to_string(), port))
}

/// What the request `head` asks for; `None` when it is not one for a proxy.
fn way(head: &str) -> Option<Way> {
    let (line, fields) = head.split_once("\r\n")?;
    let mut words = line.split(' ');
    let (method, target, version) = (words.next()?, words.next()?, words.next()?);
    if method == "CONNECT" {
        let (host, port) = parts(target, 443)?;
        return Some(Way {
            host,
            port,
            first: Vec::new(),
        });
    }
    let rest = target.strip_prefix("http://")?;
    let split = rest.find(['/', '?']).unwrap_or(rest.len());
    let (place, path) = rest.split_at(split);
    let (host, port) = parts(place.rsplit('@').next()?, 80)?;
    let slash = if path.starts_with('/') { "" } else { "/" };
    // One request for each connection: the next one may be for another host. And the host that
    // was asked for is the one that is named: a server of many hosts goes by the field.
    let mut first = format!("{method} {slash}{path} {version}\r\nHost: {place}\r\n");
    for field in fields.split("\r\n").filter(|field| !field.is_empty()) {
        let name = field.split(':').next().unwrap_or_default();
        let own = [
            "host",
            "connection",
            "proxy-connection",
            "proxy-authorization",
        ];
        if !own.iter().any(|one| name.trim().eq_ignore_ascii_case(one)) {
            first.push_str(field);
            first.push_str("\r\n");
        }
    }
    first.push_str("Connection: close\r\n\r\n");
    Some(Way {
        host,
        port,
        first: first.into_bytes(),
    })
}

fn refuse(client: &mut TcpStream, status: &str, reason: &str) -> std::io::Result<()> {
    let body = format!("{reason}\n");
    write!(
        client,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn serve(mut client: TcpStream, allowed: &[String]) -> std::io::Result<()> {
    client.set_read_timeout(Some(HEAD_TIMEOUT))?;
    let mut read = Vec::new();
    let mut piece = [0; 4096];
    let end = loop {
        let count = client.read(&mut piece)?;
        if count == 0 {
            return Ok(());
        }
        read.extend_from_slice(&piece[..count]);
        if let Some(at) = read.windows(4).position(|four| four == b"\r\n\r\n") {
            break at + 4;
        }
        if read.len() > HEAD_LIMIT {
            return refuse(
                &mut client,
                "431 Request Header Fields Too Large",
                "Too long",
            );
        }
    };
    let Some(way) = std::str::from_utf8(&read[..end]).ok().and_then(way) else {
        return refuse(&mut client, "400 Bad Request", "Not a request for a proxy");
    };
    if !allows(allowed, &way.host) {
        let reason = format!(
            "The user does not let the agent's commands reach {}",
            way.host
        );
        return refuse(&mut client, "403 Host Not Allowed", &reason);
    }
    let reached = (way.host.as_str(), way.port)
        .to_socket_addrs()
        .and_then(|addresses| {
            let mut last = std::io::Error::from(std::io::ErrorKind::NotFound);
            for address in addresses {
                match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
                    Ok(server) => return Ok(server),
                    Err(error) => last = error,
                }
            }
            Err(last)
        });
    let mut server = match reached {
        Ok(server) => server,
        Err(error) => return refuse(&mut client, "502 Bad Gateway", &error.to_string()),
    };
    client.set_read_timeout(None)?;
    if way.first.is_empty() {
        client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")?;
    } else {
        server.write_all(&way.first)?;
    }
    server.write_all(&read[end..])?;
    let (mut from, mut to) = (client.try_clone()?, server.try_clone()?);
    let sending = std::thread::spawn(move || {
        let _ = std::io::copy(&mut from, &mut to);
        let _ = to.shutdown(Shutdown::Write);
    });
    let _ = std::io::copy(&mut server, &mut client);
    let _ = client.shutdown(Shutdown::Both);
    let _ = server.shutdown(Shutdown::Both);
    let _ = sending.join();
    Ok(())
}

/// The variables that have programs go through the proxy at `port`.
#[cfg_attr(windows, allow(dead_code))]
pub fn variables(port: u16) -> Vec<(&'static str, String)> {
    let address = format!("http://127.0.0.1:{port}");
    let near = "localhost,127.0.0.1,::1";
    let mut variables: Vec<(&'static str, String)> = [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ]
    .map(|name| (name, address.clone()))
    .to_vec();
    variables.extend(["NO_PROXY", "no_proxy"].map(|name| (name, near.to_string())));
    // Java goes by none of these.
    variables.push((
        "JAVA_TOOL_OPTIONS",
        format!(
            "-Dhttp.proxyHost=127.0.0.1 -Dhttp.proxyPort={port} -Dhttps.proxyHost=127.0.0.1 \
             -Dhttps.proxyPort={port} -Dhttp.nonProxyHosts=localhost|127.0.0.1"
        ),
    ));
    variables
}

#[cfg(test)]
#[path = "ai_gateway_test.rs"]
mod tests;
