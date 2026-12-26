//! Serves the application's pages to a browser on this computer, against a core without windows:
//! what the click tests in `frontend/e2e` drive, through the example `page_host`.
//!
//! It listens on 127.0.0.1 only and answers only pages it served itself, which know a token.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use devforge_base::{Error, Result};
use serde_json::json;

use super::{Headless, lock};
use crate::remote::Reach;
use crate::remote::client::{Here, Link};
use crate::remote::link::{Errand, Start};
use crate::{Bridge, Outbound};

/// The label of the one window there is.
const WINDOW: &str = "project-1";

/// Stands in for the shell's side of the page.
const SHIM: &str = r#"
const callbacks = new Map(); let next = 1; const sources = {};
// The label of a page: this one, or that of a project added to the window.
const own = (page) => page ?? "project-1";
// One after the other: the application's own channel keeps the order too.
let sending = Promise.resolve();
const post = (path, page, body) => {
  const sent = sending.then(() => fetch(path, { method: "POST", headers: { "x-token": TOKEN, "x-page": page }, body }));
  sending = sent.catch(() => {});
  return sent;
};
window.isTauri = true;
window.__TAURI_INTERNALS__ = {
  metadata: { currentWindow: { label: "project-1" }, currentWebview: { label: "project-1", windowLabel: "project-1" } },
  transformCallback(callback) { const id = next++; callbacks.set(id, callback); return id; },
  unregisterCallback(id) { callbacks.delete(id); },
  async invoke(command, args) {
    if (command === "dfp_connect") {
      const id = args.channel.id, page = own(args.page); let index = 0;
      sources[page]?.close();
      const source = sources[page] = new EventSource(`/events?token=${TOKEN}&page=${page}`);
      source.onmessage = (event) => {
        const { json, bytes } = JSON.parse(event.data);
        const message = bytes ? new Uint8Array(bytes).buffer : json;
        callbacks.get(id)?.({ index: index++, message });
      };
      await new Promise((resolve) => source.addEventListener("ready", resolve, { once: true }));
      return;
    }
    if (command === "dfp_send") {
      const answer = await post("/send", own(args.page), args.message);
      if (!answer.ok) throw await answer.json();
      return;
    }
    if (command === "plugin:window|is_maximized") return false;
    return 0;
  },
};
"#;

/// Where the core of the pages is.
#[derive(Debug)]
enum Behind {
    /// In this program.
    Here { host: Headless, bridge: Bridge },
    /// In a `devforge-server`, as for a project on another computer.
    There(Arc<Link>),
}

/// Nobody sits here: what the other computer wants of this one is not done.
struct Nobody;

impl Here for Nobody {
    fn errand(&self, errand: Errand) {
        eprintln!("asked by the other computer: {errand:?}");
    }

    fn menu(&self) {}
}

/// The pages in a folder, as `vite build` wrote them, showing one project.
#[derive(Debug)]
pub struct Site {
    page: PathBuf,
    project: PathBuf,
    /// Whether the welcome window is shown in place of the project.
    welcome: bool,
    token: String,
    listener: TcpListener,
    port: u16,
    behind: Behind,
}

struct Asked {
    head: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn read(stream: &TcpStream) -> Option<Asked> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut head = String::new();
    reader.read_line(&mut head).ok()?;
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(Asked {
        head,
        headers,
        body,
    })
}

fn reply(stream: &mut TcpStream, status: &str, kind: &str, body: &[u8]) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(body);
}

impl Site {
    /// The pages in `page`, showing `project` with `host`, on a free port or on `port`.
    pub fn new(host: Headless, page: &Path, project: &Path, port: Option<u16>) -> Result<Self> {
        // Tells the shell which project the window shows.
        drop(host.window(WINDOW, project, |_, _| {})?);
        let core = Arc::clone(host.core());
        let bridge = Bridge::new(Arc::new(move |window, endpoint| {
            core.session(window, endpoint)
        }));
        Self::over(Behind::Here { host, bridge }, page, project, port)
    }

    /// The pages in `page`, showing `project` with the core that `reach` runs.
    pub fn far(reach: Reach, page: &Path, project: &Path) -> Result<Self> {
        let start = Start {
            path: project.display().to_string(),
            os: "linux".into(),
            locale: "en".into(),
            ..Start::default()
        };
        let link = Link::open(reach, start, Arc::new(Nobody))?;
        let project = PathBuf::from(&link.project.path);
        Self::over(Behind::There(link), page, &project, None)
    }

    fn over(behind: Behind, page: &Path, project: &Path, port: Option<u16>) -> Result<Self> {
        let failed = |e: std::io::Error| Error::new("headless.site").with("reason", e.to_string());
        let listener = TcpListener::bind(("127.0.0.1", port.unwrap_or(0))).map_err(failed)?;
        let port = listener.local_addr().map_err(failed)?.port();
        let seed = std::time::UNIX_EPOCH
            .elapsed()
            .map_or(0, |since| since.as_nanos());
        Ok(Self {
            page: page.to_path_buf(),
            project: project.to_path_buf(),
            welcome: false,
            token: format!("{:x}{seed:x}", std::process::id()),
            listener,
            port,
            behind,
        })
    }

    /// Shows the welcome window, as before a project is opened.
    pub fn welcome(mut self) -> Self {
        self.welcome = true;
        self
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    /// Answers until the input of this program ends, then stops what the pages started and the
    /// program.
    pub fn serve_while_asked(self) {
        let core = match &self.behind {
            Behind::Here { host, .. } => Some(Arc::clone(host.core())),
            // It ends with this program.
            Behind::There(_) => None,
        };
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
            if let Some(core) = core {
                core.exiting();
            }
            std::process::exit(0);
        });
        self.serve();
    }

    /// Answers until the program ends.
    pub fn serve(self) {
        let site = Arc::new(self);
        for stream in site.listener.incoming().flatten() {
            let answering = Arc::clone(&site);
            std::thread::spawn(move || answering.answer(stream));
        }
    }

    fn answer(&self, mut stream: TcpStream) {
        let Some(asked) = read(&stream) else { return };
        let mut words = asked.head.split_whitespace();
        let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or("/"));
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let has =
            |name: &str, value: &str| asked.headers.iter().any(|(n, v)| n == name && v == value);
        if !has("host", &format!("127.0.0.1:{}", self.port)) {
            return reply(&mut stream, "403 Forbidden", "text/plain", b"");
        }
        let trusted =
            has("x-token", &self.token) || query.starts_with(&format!("token={}&", self.token));
        match (method, path) {
            ("POST", "/send") if trusted => {
                let text = String::from_utf8_lossy(&asked.body);
                let sent = match &self.behind {
                    Behind::Here { bridge, .. } => {
                        let page = asked.headers.iter().find(|(name, _)| name == "x-page");
                        bridge.send(page.map_or(WINDOW, |(_, page)| page), &text)
                    }
                    Behind::There(link) => link.message(&text),
                };
                match sent {
                    Ok(()) => reply(&mut stream, "200 OK", "text/plain", b""),
                    Err(error) => {
                        let body = serde_json::to_vec(&error).unwrap_or_default();
                        reply(&mut stream, "400 Bad Request", "application/json", &body);
                    }
                }
            }
            ("GET", "/events") if trusted => {
                let page = query.split_once("&page=").map_or(WINDOW, |(_, page)| page);
                self.events(stream, page);
            }
            ("GET", "/") => self.index(&mut stream),
            ("GET", _) => self.file(&mut stream, path),
            _ => reply(&mut stream, "403 Forbidden", "text/plain", b""),
        }
    }

    fn index(&self, stream: &mut TcpStream) {
        let Ok(text) = std::fs::read_to_string(self.page.join("index.html")) else {
            return reply(stream, "404 Not Found", "text/plain", b"");
        };
        let name = self.project.file_name().map(|n| n.to_string_lossy());
        // Not macOS: the menus are then in the page.
        let mut boot = json!({ "os": "linux", "theme": "light", "view": { "kind": "project",
            "project": { "path": self.project, "name": name } } });
        if self.welcome {
            boot["view"] = json!({ "kind": "welcome" });
        }
        if let Behind::There(link) = &self.behind {
            boot["remote"] = link.reach.title.as_str().into();
        }
        let script = format!(
            "<script>const TOKEN = {:?}; window.__DEVFORGE_BOOT__ = {boot};{SHIM}</script>",
            self.token
        );
        let text = text.replacen("<head>", &format!("<head>{script}"), 1);
        reply(
            stream,
            "200 OK",
            "text/html; charset=utf-8",
            text.as_bytes(),
        );
    }

    fn file(&self, stream: &mut TcpStream, path: &str) {
        if let Some(asked) = path.strip_prefix("/plugin/") {
            let found = match &self.behind {
                Behind::Here { host, .. } => host
                    .core()
                    .plugin_files()
                    .resolve(asked)
                    .ok()
                    .and_then(|f| Some((std::fs::read(&f.file).ok()?, f.mime.to_string()))),
                Behind::There(link) => link.file(asked).map(|(body, kind, _)| (body, kind)),
            };
            return match found {
                Some((body, kind)) => reply(stream, "200 OK", &kind, &body),
                None => reply(stream, "404 Not Found", "text/plain", b""),
            };
        }
        let kind = match path.rsplit('.').next().unwrap_or("") {
            "js" => "text/javascript",
            "css" => "text/css",
            "png" => "image/png",
            "svg" => "image/svg+xml",
            "woff2" => "font/woff2",
            _ => "application/octet-stream",
        };
        if path.contains("..") {
            return reply(stream, "404 Not Found", "text/plain", b"");
        }
        match std::fs::read(self.page.join(path.trim_start_matches('/'))) {
            Ok(body) if kind == "text/javascript" => {
                let text = String::from_utf8_lossy(&body).replace(
                    "devforge-plugin://localhost",
                    &format!("http://127.0.0.1:{}/plugin", self.port),
                );
                reply(stream, "200 OK", kind, text.as_bytes());
            }
            Ok(body) => reply(stream, "200 OK", kind, &body),
            Err(_) => reply(stream, "404 Not Found", "text/plain", b""),
        }
    }

    fn events(&self, mut stream: TcpStream, page: &str) {
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\n\r\n"
        );
        let Ok(out) = stream.try_clone() else { return };
        let out = Mutex::new(out);
        let deliver = move |outbound| {
            let message = match outbound {
                Outbound::Json(text) => format!("{{\"json\":{text}}}"),
                Outbound::Bytes(bytes) => json!({ "bytes": bytes }).to_string(),
            };
            let mut out = lock(&out);
            write!(out, "data: {message}\n\n")
                .and_then(|()| out.flush())
                .is_ok()
        };
        let connected = match &self.behind {
            Behind::Here { bridge, .. } => bridge.connect(page, deliver),
            Behind::There(link) => link.page(deliver),
        };
        if connected.is_ok() {
            let _ = write!(stream, "event: ready\ndata: 1\n\n");
            let _ = stream.flush();
        }
    }
}

#[cfg(test)]
#[path = "headless_site_test.rs"]
mod tests;
