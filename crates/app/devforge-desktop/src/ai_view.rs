//! The agent's look at a web page being worked on: a page this computer serves is opened in the
//! installed browser, without a window and with a profile of its own, and drawn as a picture.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use devforge_ai::Sandbox;
use devforge_ai::agent::{Risk, ToolSpec};
use devforge_ai::model::{Picture, ToolDef};
use devforge_base::{CancellationToken, Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx};

const TICK: Duration = Duration::from_millis(50);
/// How long a page that is never quiet may take, and the most the model may ask for.
const SECONDS: u64 = 5;
const MOST_SECONDS: u64 = 30;
/// What the browser may take beyond that, to start and to draw.
const GRACE: Duration = Duration::from_secs(20);
const SIZE: (u32, u32) = (1280, 800);
/// Models look at no more than this on a side.
const SIDE: u32 = 1568;
/// How long nothing has to happen for the page to be done.
const QUIET: Duration = Duration::from_millis(1000);
/// The largest picture that is sent, in base64.
const PICTURE_CHARS: usize = 5_000_000;
const MOST_MESSAGE: usize = 64 << 20;
const MESSAGES: usize = 30;
const MESSAGE: usize = 500;

/// The browsers that can draw a page without a window, those of the search path by name.
const NAMES: [&str; 6] = [
    "google-chrome",
    "google-chrome-stable",
    "chromium",
    "chromium-browser",
    "microsoft-edge",
    "msedge",
];

/// Where installers put them.
fn places() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        let home = std::env::home_dir().unwrap_or_default();
        [
            "Google Chrome.app/Contents/MacOS/Google Chrome",
            "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "Chromium.app/Contents/MacOS/Chromium",
        ]
        .iter()
        .flat_map(|app| {
            [
                Path::new("/Applications").join(app),
                home.join("Applications").join(app),
            ]
        })
        .collect()
    } else if cfg!(windows) {
        ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .iter()
            .filter_map(std::env::var_os)
            .flat_map(|folder| {
                let folder = PathBuf::from(folder);
                [
                    folder.join("Google/Chrome/Application/chrome.exe"),
                    folder.join("Microsoft/Edge/Application/msedge.exe"),
                ]
            })
            .collect()
    } else {
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path)
            .flat_map(|folder| NAMES.map(|name| folder.join(name)))
            .collect()
    }
}

fn browser() -> Option<PathBuf> {
    places().into_iter().find(|place| place.is_file())
}

/// The host and port of `url` when it is a page of this computer.
/// Errors: `ai.tool-page-not-local`.
fn local(url: &str) -> Result<(String, u16)> {
    let refused = || Error::new("ai.tool-page-not-local").with("url", url);
    let (rest, usual) = if let Some(rest) = url.strip_prefix("http://") {
        (rest, 80)
    } else if let Some(rest) = url.strip_prefix("https://") {
        (rest, 443)
    } else {
        return Err(refused());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (host, port.parse().map_err(|_| refused())?),
        _ => (authority, usual),
    };
    let named = host.strip_suffix(".localhost").is_some_and(|name| {
        name.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-.".contains(c))
    });
    match host {
        "[::1]" => Ok(("::1".into(), port)),
        "127.0.0.1" => Ok((host.into(), port)),
        _ if host == "localhost" || named => Ok(("localhost".into(), port)),
        _ => Err(refused()),
    }
}

/// Whether something answers there.
fn answers(host: &str, port: u16) -> bool {
    (host, port).to_socket_addrs().is_ok_and(|mut addresses| {
        addresses
            .any(|address| TcpStream::connect_timeout(&address, Duration::from_secs(2)).is_ok())
    })
}

/// A connection to the browser, speaking its DevTools protocol.
struct Browser {
    socket: WebSocket<TcpStream>,
    last: u64,
    /// The page's, once it is open.
    session: Option<String>,
    seen: Seen,
}

/// What was heard of the page.
#[derive(Debug, Default)]
struct Seen {
    loaded: bool,
    /// The requests under way.
    asked: HashSet<String>,
    console: Vec<String>,
}

impl Seen {
    fn hear(&mut self, method: &str, params: &Value) {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        match method {
            "Page.loadEventFired" => self.loaded = true,
            "Network.requestWillBeSent" => {
                self.asked.insert(text(&params["requestId"]));
            }
            "Network.loadingFinished" | "Network.loadingFailed" => {
                self.asked
                    .remove(params["requestId"].as_str().unwrap_or_default());
            }
            "Runtime.consoleAPICalled" => {
                let said: Vec<String> = params["args"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|arg| match &arg["value"] {
                        Value::Null => text(&arg["description"]),
                        Value::String(value) => value.clone(),
                        value => value.to_string(),
                    })
                    .collect();
                self.say(&text(&params["type"]), &said.join(" "));
            }
            "Runtime.exceptionThrown" => {
                let details = &params["exceptionDetails"];
                let thrown = &details["exception"]["description"];
                self.say(
                    "exception",
                    thrown.as_str().unwrap_or(&text(&details["text"])),
                );
            }
            "Log.entryAdded" => {
                let entry = &params["entry"];
                let said = format!("{} {}", text(&entry["text"]), text(&entry["url"]));
                self.say(&text(&entry["level"]), said.trim());
            }
            _ => {}
        }
    }

    fn say(&mut self, level: &str, said: &str) {
        let said: String = said.chars().take(MESSAGE).collect();
        self.console.push(format!("{level}: {said}"));
    }
}

fn failed(reason: impl Into<String>) -> Error {
    Error::new("ai.tool-page-failed").with("reason", reason.into())
}

impl Browser {
    /// Connects to the browser that keeps its things in `profile`, once it says where it
    /// listens. `None` while it does not.
    fn connect(profile: &Path) -> Result<Option<Self>> {
        let Ok(told) = std::fs::read_to_string(profile.join("DevToolsActivePort")) else {
            return Ok(None);
        };
        let Some((port, path)) = told.trim().split_once('\n') else {
            return Ok(None);
        };
        let port: u16 = port.trim().parse().map_err(|_| failed("no port"))?;
        let stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| failed(e.to_string()))?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| failed(e.to_string()))?;
        let url = format!("ws://127.0.0.1:{port}{}", path.trim());
        // A picture comes as one message.
        let config = WebSocketConfig::default()
            .max_message_size(Some(MOST_MESSAGE))
            .max_frame_size(Some(MOST_MESSAGE));
        let (socket, _) = tungstenite::client::client_with_config(url, stream, Some(config))
            .map_err(|e| failed(e.to_string()))?;
        socket
            .get_ref()
            .set_read_timeout(Some(TICK))
            .map_err(|e| failed(e.to_string()))?;
        Ok(Some(Self {
            socket,
            last: 0,
            session: None,
            seen: Seen::default(),
        }))
    }

    /// The next message, if one comes soon.
    fn read(&mut self) -> Result<Option<Value>> {
        match self.socket.read() {
            Ok(Message::Text(text)) => {
                let message: Value =
                    serde_json::from_str(&text).map_err(|e| failed(e.to_string()))?;
                let method = message["method"].as_str().unwrap_or_default();
                self.seen.hear(method, &message["params"]);
                // A page that asks something waits for the answer.
                if method == "Page.javascriptDialogOpening" {
                    self.send("Page.handleJavaScriptDialog", &json!({ "accept": false }))?;
                }
                Ok(Some(message))
            }
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                Ok(None)
            }
            Err(error) => Err(failed(error.to_string())),
        }
    }

    fn send(&mut self, method: &str, params: &Value) -> Result<u64> {
        self.last += 1;
        let mut message = json!({ "id": self.last, "method": method, "params": params });
        if let Some(session) = &self.session {
            message["sessionId"] = json!(session);
        }
        self.socket
            .send(Message::text(message.to_string()))
            .map_err(|e| failed(e.to_string()))?;
        Ok(self.last)
    }

    /// Asks the browser and waits for its answer.
    fn ask(&mut self, method: &str, params: &Value, watch: &Watch<'_>) -> Result<Value> {
        let id = self.send(method, params)?;
        loop {
            watch.check()?;
            let Some(mut message) = self.read()? else {
                continue;
            };
            if message["id"].as_u64() != Some(id) {
                continue;
            }
            if let Some(error) = message["error"]["message"].as_str() {
                return Err(failed(error));
            }
            return Ok(message["result"].take());
        }
    }

    /// Opens `url` in a window of `size` and draws it once it is quiet, or `wait` is over.
    fn draw(
        &mut self,
        url: &str,
        (width, height): (u32, u32),
        wait: Duration,
        watch: &Watch<'_>,
    ) -> Result<String> {
        let page = self.ask(
            "Target.createTarget",
            &json!({ "url": "about:blank" }),
            watch,
        )?;
        let to = json!({ "targetId": page["targetId"], "flatten": true });
        let attached = self.ask("Target.attachToTarget", &to, watch)?;
        self.session = attached["sessionId"].as_str().map(str::to_string);
        for domain in ["Page", "Runtime", "Log", "Network"] {
            self.ask(&format!("{domain}.enable"), &json!({}), watch)?;
        }
        let window = json!({
            "width": width, "height": height, "deviceScaleFactor": 1, "mobile": false
        });
        self.ask("Emulation.setDeviceMetricsOverride", &window, watch)?;
        self.seen = Seen::default();
        let began = Instant::now();
        // It is answered when the page begins to come, which may be long after.
        self.send("Page.navigate", &json!({ "url": url }))?;
        let mut busy = Instant::now();
        while began.elapsed() < wait {
            watch.check()?;
            if self.read()?.is_some() || !self.seen.loaded || !self.seen.asked.is_empty() {
                busy = Instant::now();
            } else if busy.elapsed() > QUIET {
                break;
            }
        }
        let drawn = self.ask("Page.captureScreenshot", &json!({ "format": "png" }), watch)?;
        match drawn["data"].as_str() {
            Some(data) if data.len() <= PICTURE_CHARS => Ok(data.to_string()),
            Some(_) => Err(failed("the picture is too large: ask for a smaller window")),
            None => Err(failed("the browser drew nothing")),
        }
    }
}

/// When to give up.
struct Watch<'a> {
    until: Instant,
    token: &'a CancellationToken,
}

impl Watch<'_> {
    fn check(&self) -> Result<()> {
        if self.token.is_cancelled() {
            Err(Error::cancelled())
        } else if Instant::now() > self.until {
            Err(failed("the browser took too long"))
        } else {
            Ok(())
        }
    }
}

/// Draws a page this computer serves.
#[derive(Debug)]
pub struct ViewPage;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    url: String,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    wait_seconds: Option<u64>,
}

impl AgentTool for ViewPage {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            def: ToolDef {
                name: "view_page".into(),
                description: "Look at a web page that this computer serves (localhost), such as \
                              the one you are working on: you get a picture of it and what it \
                              wrote to the browser's console. Start its server first. width and \
                              height are the window's, in pixels: use them to see how it looks \
                              on a phone. It is drawn once nothing more loads, at the latest after \
                              waitSeconds. It is opened anew each time, signed in nowhere."
                    .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "minLength": 1 },
                        "width": { "type": "integer", "minimum": 320, "maximum": SIDE },
                        "height": { "type": "integer", "minimum": 200, "maximum": SIDE },
                        "waitSeconds": { "type": "integer", "minimum": 1, "maximum": MOST_SECONDS }
                    },
                    "required": ["url"],
                    "additionalProperties": false
                }),
            },
            risk: Risk::Execute,
        }
    }

    fn available(&self) -> bool {
        browser().is_some()
    }

    fn run(&self, cx: &ToolCx<'_>, value: &Value) -> Result<ToolAnswer> {
        let input: Input = serde_json::from_value(value.clone())
            .map_err(|e| Error::new("ai.tool-input-invalid").with("reason", e.to_string()))?;
        let url = input.url.trim();
        let (host, port) = local(url)?;
        let browser = browser().ok_or_else(|| Error::new("ai.tool-no-browser"))?;
        if !answers(&host, port) {
            return Err(Error::new("ai.tool-page-unreachable").with("url", url));
        }
        let width = input.width.unwrap_or(SIZE.0).clamp(320, SIDE);
        let height = input.height.unwrap_or(SIZE.1).clamp(200, SIDE);
        let wait =
            Duration::from_secs(input.wait_seconds.unwrap_or(SECONDS).clamp(1, MOST_SECONDS));
        let (picture, said) = draw(cx, &browser, url, (width, height), wait)?;
        let mut text = format!("{url} at {width}×{height}, as in the picture.");
        if said.is_empty() {
            text.push_str("\nIt wrote nothing to the console.");
        } else {
            text.push_str("\nThe console:");
            for message in said.iter().take(MESSAGES) {
                text.push_str("\n- ");
                text.push_str(message);
            }
            if said.len() > MESSAGES {
                text.push_str(&format!("\n({} more)", said.len() - MESSAGES));
            }
        }
        Ok(ToolAnswer {
            text,
            pictures: vec![Picture {
                media_type: "image/png".into(),
                data: picture,
            }],
            ..ToolAnswer::default()
        })
    }
}

/// The picture of `url` (base64) and what it wrote to the console.
/// Errors: `ai.tool-page-failed` (`reason`), a cancelled error.
fn draw(
    cx: &ToolCx<'_>,
    browser: &Path,
    url: &str,
    size: (u32, u32),
    wait: Duration,
) -> Result<(String, Vec<String>)> {
    let folder = tempfile::tempdir().map_err(|e| failed(e.to_string()))?;
    let mut command = Command::new(browser);
    command
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-background-networking",
            "--disable-sync",
            "--mute-audio",
            "--hide-scrollbars",
            // One that is free: it writes which into its folder.
            "--remote-debugging-port=0",
        ])
        .arg(format!("--user-data-dir={}", folder.path().display()));
    if cx.sandbox == Sandbox::Offline {
        command.arg(
            "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE localhost , EXCLUDE *.localhost , \
             EXCLUDE 127.0.0.1 , EXCLUDE [::1]",
        );
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().map_err(|e| failed(e.to_string()))?;
    let watch = Watch {
        until: Instant::now() + wait + GRACE,
        token: cx.token,
    };
    let drawn = (|| {
        let mut browser = loop {
            watch.check()?;
            if let Some(browser) = Browser::connect(folder.path())? {
                break browser;
            }
            if let Ok(Some(status)) = child.try_wait() {
                return Err(failed(format!("the browser ended ({status})")));
            }
            std::thread::sleep(TICK);
        };
        let picture = browser.draw(url, size, wait, &watch)?;
        Ok((picture, browser.seen.console))
    })();
    crate::executions::terminate(child.id(), true);
    let _ = child.kill();
    let _ = child.wait();
    drawn
}

#[cfg(test)]
#[path = "ai_view_test.rs"]
mod tests;
