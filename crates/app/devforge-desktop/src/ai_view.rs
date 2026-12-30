//! The agent's look at a web page being worked on: a page this computer serves is opened in the
//! installed browser, without a window and with a profile of its own, and drawn as a picture.

use std::collections::{BTreeMap, HashSet};
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use devforge_ai::Sandbox;
use devforge_ai::agent::{Risk, ToolSpec};
use devforge_ai::model::{Picture, ToolDef};
use devforge_base::{CancellationToken, Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

use crate::ai_paths::{Place, kept_home, place};
use crate::ai_tools::{AgentTool, ToolAnswer, ToolCx};
use crate::ai_view_steps::{Action, Step, asking, key, problem, schema};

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
const STEPS: usize = 20;
/// How long a step waits for what it is done to.
const APPEARS: Duration = Duration::from_secs(5);
/// How long the page may stay busy after a step.
const SETTLES: Duration = Duration::from_secs(3);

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
    /// What the page has begun to drag, for the browser to be told where it goes.
    dragged: Option<Value>,
}

impl Seen {
    fn hear(&mut self, method: &str, params: &Value) {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        match method {
            "Page.loadEventFired" => self.loaded = true,
            "Input.dragIntercepted" => self.dragged = Some(params["data"].clone()),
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

    /// Opens `url` in a window of `size`, with what was `kept` of an earlier look, and waits
    /// until it is quiet, or `wait` is over.
    fn open(
        &mut self,
        url: &str,
        (width, height): (u32, u32),
        wait: Duration,
        kept: Option<&Kept>,
        watch: &Watch<'_>,
    ) -> Result<()> {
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
        if let Some(kept) = kept {
            let cookies = json!({ "cookies": kept.cookies });
            self.ask("Network.setCookies", &cookies, watch)?;
            let source = json!({ "source": kept.script() });
            self.ask("Page.addScriptToEvaluateOnNewDocument", &source, watch)?;
        }
        self.seen = Seen::default();
        // It is answered when the page begins to come, which may be long after.
        self.send("Page.navigate", &json!({ "url": url }))?;
        self.settle(QUIET, wait, watch)
    }

    /// Waits until nothing happened for `quiet`, or `wait` is over.
    fn settle(&mut self, quiet: Duration, wait: Duration, watch: &Watch<'_>) -> Result<()> {
        let began = Instant::now();
        let mut busy = Instant::now();
        while began.elapsed() < wait {
            watch.check()?;
            if self.read()?.is_some() || !self.seen.loaded || !self.seen.asked.is_empty() {
                busy = Instant::now();
            } else if busy.elapsed() > quiet {
                break;
            }
        }
        Ok(())
    }

    /// What `function` of the page's (see ai_view_page.js) answers.
    fn page(&mut self, function: &str, arguments: &[&str], watch: &Watch<'_>) -> Result<Value> {
        self.evaluate(&asking(function, arguments), watch)
    }

    fn evaluate(&mut self, expression: &str, watch: &Watch<'_>) -> Result<Value> {
        let asked =
            json!({ "expression": expression, "returnByValue": true, "awaitPromise": true });
        let mut answer = self.ask("Runtime.evaluate", &asked, watch)?;
        if let Some(thrown) = answer["exceptionDetails"]["exception"]["description"].as_str() {
            return Err(failed(thrown.lines().next().unwrap_or(thrown)));
        }
        Ok(answer["result"]["value"].take())
    }

    /// What the page keeps of a user that signed in, added to what was `kept` before.
    fn keep(&mut self, kept: &mut Kept, watch: &Watch<'_>) -> Result<()> {
        let all = self.ask("Network.getAllCookies", &json!({}), watch)?;
        let cookies = all["cookies"].as_array().into_iter().flatten();
        kept.cookies = cookies.filter_map(cookie).collect();
        let origin = self.evaluate("location.origin", watch)?;
        let items = self.evaluate(STORED, watch)?;
        if let (Some(origin), Some(items)) = (origin.as_str(), items.as_str())
            && local(origin).is_ok()
        {
            kept.stored.insert(origin.into(), items.into());
        }
        Ok(())
    }

    fn mouse(&mut self, kind: &str, at: &Value, held: bool, watch: &Watch<'_>) -> Result<()> {
        let moved = kind == "mouseMoved";
        let event = json!({
            "type": kind, "x": at["x"], "y": at["y"],
            "button": if moved && !held { "none" } else { "left" },
            "buttons": u8::from(held), "clickCount": u8::from(!moved)
        });
        self.ask("Input.dispatchMouseEvent", &event, watch)?;
        Ok(())
    }

    /// Drags what is at `from` onto `target`, both for pages that follow the mouse and for those
    /// that use the browser's own dragging; what kept it from being done, in words.
    fn drag(&mut self, from: &Value, target: &str, watch: &Watch<'_>) -> Result<Option<String>> {
        self.ask(
            "Input.setInterceptDrags",
            &json!({ "enabled": true }),
            watch,
        )?;
        self.seen.dragged = None;
        self.mouse("mouseMoved", from, false, watch)?;
        self.mouse("mousePressed", from, true, watch)?;
        let to = self.page("place", &[target], watch)?;
        if let Some((said, _)) = problem(&to) {
            self.mouse("mouseReleased", from, false, watch)?;
            return Ok(Some(format!("where to drop it: {said}")));
        }
        let between = |part: f64| {
            let along = |key: &str| {
                let (a, b) = (from[key].as_f64(), to[key].as_f64());
                let (a, b) = (a.unwrap_or_default(), b.unwrap_or_default());
                a + (b - a) * part
            };
            json!({ "x": along("x"), "y": along("y") })
        };
        // Not in one leap: a page takes a small move for a click that trembled.
        for part in [0.1, 0.3, 0.6, 0.9, 1.0] {
            if self.seen.dragged.is_none() {
                self.mouse("mouseMoved", &between(part), true, watch)?;
                self.settle(TICK, TICK * 2, watch)?;
            }
        }
        if let Some(data) = self.seen.dragged.take() {
            for kind in ["dragEnter", "dragOver", "drop"] {
                let event = json!({ "type": kind, "x": to["x"], "y": to["y"], "data": data });
                self.ask("Input.dispatchDragEvent", &event, watch)?;
            }
        }
        self.mouse("mouseReleased", &to, false, watch)?;
        Ok(None)
    }

    /// Puts `file` in the field of `target` that takes files.
    fn upload(&mut self, target: &str, file: &Path, watch: &Watch<'_>) -> Result<Option<String>> {
        let asked = json!({ "expression": asking("files", &[target]) });
        let field = self.ask("Runtime.evaluate", &asked, watch)?;
        let Some(field) = field["result"]["objectId"].as_str() else {
            return Ok(Some(
                "nothing of that name takes files; name the input with css=".into(),
            ));
        };
        let files = json!({ "files": [file.display().to_string()], "objectId": field });
        self.ask("DOM.setFileInputFiles", &files, watch)?;
        Ok(None)
    }

    /// Does `step`; what kept it from being done, in words.
    fn step(
        &mut self,
        step: &Step,
        file: Option<&Path>,
        watch: &Watch<'_>,
    ) -> Result<Option<String>> {
        let (target, text) = (step.target.trim(), step.text.as_str());
        let began = Instant::now();
        let answer = loop {
            let answer = match step.action {
                Action::Click | Action::Drag => self.page("place", &[target], watch)?,
                Action::Fill => self.page("enter", &[target], watch)?,
                Action::Select => self.page("choose", &[target, text], watch)?,
                Action::Press | Action::Upload => json!({}),
            };
            match problem(&answer) {
                None => break answer,
                Some((said, again)) if !again || began.elapsed() > APPEARS => {
                    return Ok(Some(said));
                }
                // The page may still be getting there.
                Some(_) => self.settle(QUIET / 4, QUIET / 2, watch)?,
            }
        };
        match step.action {
            Action::Click => {
                self.mouse("mouseMoved", &answer, false, watch)?;
                self.mouse("mousePressed", &answer, true, watch)?;
                self.mouse("mouseReleased", &answer, false, watch)?;
            }
            Action::Drag => {
                if let Some(said) = self.drag(&answer, text.trim(), watch)? {
                    return Ok(Some(said));
                }
            }
            Action::Upload => {
                let Some(file) = file else {
                    return Ok(Some("there is no such file".into()));
                };
                if let Some(said) = self.upload(target, file, watch)? {
                    return Ok(Some(said));
                }
            }
            Action::Fill if answer["typed"] == false => {
                let set = self.page("set", &[target, text], watch)?;
                if let Some((said, _)) = problem(&set) {
                    return Ok(Some(said));
                }
            }
            Action::Fill if text.is_empty() => self.press("Delete", watch)?,
            Action::Fill => {
                self.ask("Input.insertText", &json!({ "text": text }), watch)?;
            }
            Action::Press => self.press(text, watch)?,
            Action::Select => {}
        }
        self.settle(QUIET / 2, SETTLES, watch)?;
        Ok(None)
    }

    fn press(&mut self, name: &str, watch: &Watch<'_>) -> Result<()> {
        let Some((key, code, number, text)) = key(name) else {
            return Ok(());
        };
        for kind in ["keyDown", "keyUp"] {
            let mut event = json!({
                "type": kind, "key": key, "code": code,
                "windowsVirtualKeyCode": number, "nativeVirtualKeyCode": number
            });
            if kind == "keyDown" && !text.is_empty() {
                event["text"] = json!(text);
            }
            self.ask("Input.dispatchKeyEvent", &event, watch)?;
        }
        Ok(())
    }

    /// Does `steps` one after the other, as long as the page is one of this computer; what
    /// happened, in words.
    fn act(&mut self, steps: &[Doing<'_>], watch: &Watch<'_>) -> Result<Vec<String>> {
        let mut told = Vec::new();
        for (at, (step, file)) in steps.iter().enumerate() {
            let problem = self.step(step, file.as_deref(), watch)?;
            let done = problem.is_none();
            let how = problem.map_or("done".into(), |said| format!("not done: {said}"));
            told.push(format!("{}. {}: {how}", at + 1, step.told()));
            let address = self.evaluate("location.href", watch)?;
            let address = address.as_str().unwrap_or_default();
            if local(address).is_err() {
                // Neither shown nor touched: only this computer's pages are the agent's to use.
                self.ask("Page.navigate", &json!({ "url": "about:blank" }), watch)?;
                told.push(format!(
                    "It led to {address}, which is not of this computer: it was left there."
                ));
                break;
            }
            if !done {
                let left = steps.len() - at - 1;
                if left > 0 {
                    told.push(format!("The {left} steps after it were not tried."));
                }
                break;
            }
        }
        Ok(told)
    }

    fn picture(&mut self, watch: &Watch<'_>) -> Result<String> {
        let drawn = self.ask("Page.captureScreenshot", &json!({ "format": "png" }), watch)?;
        match drawn["data"].as_str() {
            Some(data) if data.len() <= PICTURE_CHARS => Ok(data.to_string()),
            Some(_) => Err(failed("the picture is too large: ask for a smaller window")),
            None => Err(failed("the browser drew nothing")),
        }
    }
}

/// A step with the file it uploads.
type Doing<'a> = (&'a Step, Option<PathBuf>);

/// What a page of this computer keeps of who is signed in: only as long as the program runs, and
/// for one project each.
#[derive(Debug, Clone, Default, PartialEq)]
struct Kept {
    cookies: Vec<Value>,
    /// The local storage of each origin, as JSON.
    stored: BTreeMap<String, String>,
}

static KEPT: Mutex<BTreeMap<PathBuf, Kept>> = Mutex::new(BTreeMap::new());

/// What the page's origin has stored, as JSON; some pages may store nothing.
const STORED: &str =
    "(() => { try { return JSON.stringify(localStorage); } catch { return null; } })()";

/// `told` by the browser as it takes it again; none when it is of another computer.
fn cookie(told: &Value) -> Option<Value> {
    let domain = told["domain"].as_str()?.trim_start_matches('.');
    local(&format!("http://{domain}")).ok()?;
    let mut cookie = json!({});
    for key in [
        "name", "value", "domain", "path", "secure", "httpOnly", "sameSite",
    ] {
        if !told[key].is_null() {
            cookie[key] = told[key].clone();
        }
    }
    // One of a session has none, or a negative one.
    if told["session"] != true && told["expires"].as_f64().is_some_and(|at| at > 0.0) {
        cookie["expires"] = told["expires"].clone();
    }
    Some(cookie)
}

impl Kept {
    /// What puts the stored items back before the page's own scripts run.
    fn script(&self) -> String {
        format!(
            "(() => {{ try {{ const kept = {}[location.origin]; if (kept && localStorage.length \
             === 0) for (const [key, value] of Object.entries(JSON.parse(kept))) \
             localStorage.setItem(key, value); }} catch {{}} }})()",
            json!(self.stored)
        )
    }
}

/// The file at `path` of the project, for a page to be given: one that may be read.
/// Errors: `ai.tool-not-found` (`path`).
fn given(cx: &ToolCx<'_>, path: &str) -> Result<PathBuf> {
    let unknown = || Error::new("ai.tool-not-found").with("path", path);
    let Place::Inside(relative) = place(cx.root, &cx.root.join(path)) else {
        return Err(unknown());
    };
    let file = cx.root.join(&relative);
    if kept_home(cx.ignore, cx.root, &relative) || !file.is_file() {
        return Err(unknown());
    }
    std::fs::canonicalize(file).map_err(|_| unknown())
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
    #[serde(default)]
    steps: Vec<Step>,
    #[serde(default)]
    keep_signed_in: bool,
}

/// Whether the page's text is garbled: it is UTF-8, as its bytes tell when they are read again,
/// but the browser read it as something else. `{encoding, sample, tag, lost}`, the last two when
/// a tag is not closed and swallows the next one, which then declares nothing; else null.
const GARBLED: &str = r"(async () => {
  const text = document.documentElement?.textContent ?? '';
  if (document.characterSet === 'UTF-8' || !/[^\x00-\x7f]/.test(text)) return null;
  try {
    const limit = AbortSignal.timeout(3000);
    const bytes = await (await fetch(location.href, { signal: limit })).arrayBuffer();
    new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch { return null; }
  const named = (e) => [...e.attributes].find((a) => a.name.startsWith('<'));
  const open = [...document.querySelectorAll('*')].find(named);
  const sample = (document.title || document.body?.innerText || '').trim().slice(0, 40);
  return { encoding: document.characterSet, sample, tag: open?.localName, lost: open && named(open).name };
})()";

/// What the model is told of a page whose text is garbled.
fn garbled(found: &Value) -> Option<String> {
    let encoding = found["encoding"].as_str()?;
    let sample = found["sample"].as_str().unwrap_or_default();
    let why = match (found["tag"].as_str(), found["lost"].as_str()) {
        (Some(tag), Some(lost)) => format!(
            "The cause is in the HTML: the tag <{tag} has no closing \">\", so the {lost} after it \
             is read as part of it and declares nothing. Write <{tag}>."
        ),
        _ => "Nothing tells the browser: put <meta charset=\"utf-8\"> first in <head>.".into(),
    };
    Some(format!(
        "THE PAGE IS BROKEN: its text is garbled, also in the picture, for everyone who opens it \
         (it shows \"{sample}\"). This was checked: the file is UTF-8, but the browser read it as \
         {encoding}. {why} Correct the file and look again before you say that the page works.\n\n"
    ))
}

/// What came of looking at a page.
struct Look {
    picture: String,
    console: Vec<String>,
    /// See [`GARBLED`].
    garbled: Value,
    /// What came of the steps.
    told: Vec<String>,
    /// What can be acted on, and how much more there is.
    list: Value,
    address: String,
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
                              waitSeconds. It is opened anew each time, signed in nowhere; with \
                              keepSignedIn, what a page stored to know its user is carried over \
                              to the next look that has it too, so sign in once. With \
                              steps you use it as a user would, to check that it works: click, \
                              fill (replaces what the field holds), select an option, press a \
                              key, drag onto what text names, upload the project's file that \
                              text names; target is the name users see (a button's text, a \
                              field's label) or css= and a selector. You get the picture after the last \
                              step and what can be acted on then. They stop at the first that \
                              cannot be done, and when they lead to another computer's page."
                    .into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "minLength": 1 },
                        "width": { "type": "integer", "minimum": 320, "maximum": SIDE },
                        "height": { "type": "integer", "minimum": 200, "maximum": SIDE },
                        "waitSeconds": { "type": "integer", "minimum": 1, "maximum": MOST_SECONDS },
                        "steps": { "type": "array", "items": schema(), "maxItems": STEPS },
                        "keepSignedIn": { "type": "boolean" }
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
        if input.steps.len() > STEPS {
            let reason = format!("at most {STEPS} steps");
            return Err(Error::new("ai.tool-input-invalid").with("reason", reason));
        }
        input.steps.iter().try_for_each(Step::check)?;
        let steps = input
            .steps
            .iter()
            .map(|step| {
                let upload = step.action == Action::Upload;
                let file = upload.then(|| given(cx, step.text.trim()));
                Ok((step, file.transpose()?))
            })
            .collect::<Result<Vec<Doing<'_>>>>()?;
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
        let look = draw(
            cx,
            &browser,
            url,
            (width, height),
            wait,
            &steps,
            input.keep_signed_in,
        )?;
        let (picture, said) = (look.picture, look.console);
        let address = Some(look.address).filter(|address| !address.is_empty());
        let address = address.unwrap_or_else(|| url.to_string());
        let mut text = format!("{address} at {width}×{height}, as in the picture.");
        if !look.told.is_empty() {
            text = format!("The steps:\n{}\n\n{text}", look.told.join("\n"));
        }
        let lines = look.list["lines"].as_array().into_iter().flatten();
        let lines: Vec<&str> = lines.filter_map(Value::as_str).collect();
        if !lines.is_empty() {
            text.push_str("\nWhat can be acted on:\n- ");
            text.push_str(&lines.join("\n- "));
            if let Some(more @ 1..) = look.list["more"].as_u64() {
                text.push_str(&format!("\n({more} more)"));
            }
        }
        // First, or it is passed over.
        if let Some(broken) = garbled(&look.garbled) {
            text.insert_str(0, &broken);
        }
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

/// Looks at `url` after `steps`.
/// Errors: `ai.tool-page-failed` (`reason`), a cancelled error.
fn draw(
    cx: &ToolCx<'_>,
    browser: &Path,
    url: &str,
    size: (u32, u32),
    wait: Duration,
    steps: &[Doing<'_>],
    keep: bool,
) -> Result<Look> {
    let kept = || KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let mut before = keep.then(|| kept().get(cx.root).cloned().unwrap_or_default());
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
    if cx.sandbox.level == Sandbox::Hosts {
        // It leaves out this computer by itself.
        let port = crate::ai_gateway::port(&cx.sandbox.hosts)?;
        command.arg(format!("--proxy-server=http://127.0.0.1:{port}"));
    }
    if cx.sandbox.level == Sandbox::Offline {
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
        until: Instant::now() + wait + GRACE + (APPEARS + SETTLES) * steps.len() as u32,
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
        browser.open(url, size, wait, before.as_ref(), &watch)?;
        let told = browser.act(steps, &watch)?;
        if let Some(before) = &mut before {
            browser.keep(before, &watch)?;
            kept().insert(cx.root.to_path_buf(), before.clone());
        }
        let address = browser.evaluate("location.href", &watch)?;
        let garbled = browser.evaluate(GARBLED, &watch)?;
        Ok(Look {
            garbled,
            list: browser.page("list", &[], &watch)?,
            picture: browser.picture(&watch)?,
            told,
            address: address.as_str().unwrap_or_default().to_string(),
            console: browser.seen.console,
        })
    })();
    crate::executions::terminate(child.id(), true);
    let _ = child.kill();
    let _ = child.wait();
    drawn
}

#[cfg(test)]
#[path = "ai_view_test.rs"]
mod tests;
