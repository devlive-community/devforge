//! The end of a link the window is at.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak, mpsc};
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use devforge_core::MenuNode;
use devforge_protocol::{Message, decode, encode};
use serde_json::{Value, json};

use super::Reach;
use super::link::{self, Errand, FileAsked, FileHead, Hello, Kind, Ready, Start};
use super::visit::{self, Answer, Visit};
use crate::Outbound;
use crate::projects::ProjectInfo;

/// How long the other computer may take until the project is open there: it may have to be
/// signed in to, and plugins start for the first time.
const PATIENCE: Duration = Duration::from_secs(120);
/// How long a plugin's file may take.
const FILE_PATIENCE: Duration = Duration::from_secs(30);
/// How long the program may take to end when the window closes.
const GOODBYE: Duration = Duration::from_secs(2);
/// Told to the page when the connection is lost, with `reason`.
pub const LOST: &str = "remote/lost";
/// What the page asks to have it back.
pub const RECONNECT: &str = "remote/reconnect";

type Deliver = Box<dyn Fn(Outbound) -> bool + Send>;

/// What a link does on this computer.
pub trait Here: Send + Sync {
    fn errand(&self, errand: Errand);
    fn menu(&self);
}

/// A plugin's file: its content, media type and content security policy.
pub type File = (Vec<u8>, String, Option<String>);

struct Running {
    child: Child,
    /// None once it is told to end.
    input: Option<ChildStdin>,
}

impl Drop for Running {
    fn drop(&mut self) {
        // It ends with its input, after what was typed last arrived there; over a broken
        // connection it would not.
        self.input = None;
        let deadline = Instant::now() + GOODBYE;
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A window's link to the core on another computer.
pub struct Link {
    pub reach: Reach,
    pub project: ProjectInfo,
    start: Start,
    here: Arc<dyn Here>,
    /// None while the connection is lost.
    running: Mutex<Option<Running>>,
    /// Counts connections, so that the end of an old one says nothing about this one.
    round: AtomicU64,
    page: Mutex<Option<Deliver>>,
    menu: Mutex<Vec<MenuNode>>,
    files: Mutex<HashMap<u64, mpsc::Sender<Option<File>>>>,
    visits: Mutex<HashMap<u64, mpsc::Sender<String>>>,
    /// Counts the sign-ins: a new one ends the wait for the one before.
    signing: AtomicU64,
    next: AtomicU64,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Link")
            .field("reach", &self.reach)
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The last lines a program wrote as errors: they tell why it ended.
fn last_words(errors: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let mut last = VecDeque::new();
        for line in BufReader::new(errors)
            .split(b'\n')
            .map_while(|line| line.ok())
        {
            if last.len() == 5 {
                last.pop_front();
            }
            last.push_back(String::from_utf8_lossy(&line).trim_end().to_string());
        }
        let _ = tell.send(Vec::from(last).join("\n"));
    });
    told
}

struct Opened {
    running: Running,
    output: ChildStdout,
    words: mpsc::Receiver<String>,
    project: ProjectInfo,
}

fn next<T: serde::de::DeserializeOwned>(from: &mut impl Read) -> Result<T> {
    match link::read(from)? {
        Some((Kind::Greeting, content)) => link::parse(&content),
        _ => Err(Error::new("remote.link").with("reason", "")),
    }
}

/// The first words of both ends.
fn greet(output: &mut impl Read, input: &mut impl Write, start: &Start) -> Result<ProjectInfo> {
    link::skip_to_mark(output).map_err(|said| Error::new("remote.link").with("reason", said))?;
    let hello: Hello = next(output)?;
    let here = env!("CARGO_PKG_VERSION");
    if hello.link != link::VERSION || hello.version != here {
        return Err(Error::new("remote.version")
            .with("there", hello.version)
            .with("here", here));
    }
    link::write_json(input, Kind::Greeting, start)?;
    match next(output)? {
        Ready::Project(project) => Ok(project),
        Ready::Failed(error) => Err(error),
    }
}

/// Runs the program that reaches the other computer and opens the project there.
fn connect(reach: &Reach, start: &Start) -> Result<Opened> {
    let failed = |reason: String| {
        Error::new("remote.unreachable")
            .with("host", reach.title.as_str())
            .with("reason", reason)
    };
    let mut command = Command::new(&reach.program);
    command
        .args(&reach.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = devforge_base::programs::on_search_path(&mut command)
        .spawn()
        .map_err(|e| failed(e.to_string()))?;
    let words = last_words(child.stderr.take().expect("piped"));
    let mut output = child.stdout.take().expect("piped");
    let mut input = child.stdin.take().expect("piped");
    // Reading cannot be given up on; the thread ends with the program.
    let (tell, told) = mpsc::channel();
    let start = start.clone();
    std::thread::spawn(move || {
        let project = greet(&mut output, &mut input, &start);
        let _ = tell.send((project, output, input));
    });
    let Ok((project, output, input)) = told.recv_timeout(PATIENCE) else {
        let _ = child.kill();
        let _ = child.wait();
        let said = words.recv_timeout(Duration::from_secs(1));
        return Err(failed(said.unwrap_or_default()));
    };
    let running = Running {
        child,
        input: Some(input),
    };
    match project {
        Ok(project) => Ok(Opened {
            running,
            output,
            words,
            project,
        }),
        Err(error) if error.code() == "remote.link" => {
            drop(running);
            // What the program says of itself tells more than that the line is no link.
            let said = words
                .recv_timeout(Duration::from_secs(1))
                .ok()
                .filter(|said| !said.is_empty())
                .or_else(|| error.params().get("reason").map(text));
            Err(failed(said.unwrap_or_default()))
        }
        Err(error) => Err(error),
    }
}

fn text(value: &devforge_base::ParamValue) -> String {
    match value {
        devforge_base::ParamValue::Text(text) => text.clone(),
        other => format!("{other:?}"),
    }
}

impl Link {
    /// Opens the project `start` names on the computer `reach` reaches.
    pub fn open(reach: Reach, start: Start, here: Arc<dyn Here>) -> Result<Arc<Self>> {
        let opened = connect(&reach, &start)?;
        let link = Arc::new(Self {
            reach,
            project: opened.project.clone(),
            start,
            here,
            running: Mutex::new(None),
            round: AtomicU64::new(0),
            page: Mutex::new(None),
            menu: Mutex::new(Vec::new()),
            files: Mutex::new(HashMap::new()),
            visits: Mutex::new(HashMap::new()),
            signing: AtomicU64::new(0),
            next: AtomicU64::new(1),
        });
        link.follow(opened);
        Ok(link)
    }

    fn follow(self: &Arc<Self>, opened: Opened) {
        let round = self.round.fetch_add(1, Ordering::SeqCst) + 1;
        *lock(&self.running) = Some(opened.running);
        // The window may go without a word; its link goes with it.
        let link = Arc::downgrade(self);
        let (mut output, words) = (BufReader::new(opened.output), opened.words);
        std::thread::spawn(move || {
            loop {
                let frame = link::read(&mut output);
                let Some(link) = link.upgrade() else { return };
                match frame {
                    Ok(Some((kind, content))) => link.heard(kind, content),
                    Ok(None) | Err(_) => {
                        if link.round.load(Ordering::SeqCst) == round {
                            link.lost(&words);
                        }
                        return;
                    }
                }
            }
        });
    }

    fn heard(self: &Arc<Self>, kind: Kind, content: Vec<u8>) {
        match kind {
            Kind::Message => {
                if let Ok(text) = String::from_utf8(content) {
                    self.tell(Outbound::Json(text));
                }
            }
            Kind::Bytes => self.tell(Outbound::Bytes(content)),
            Kind::File => {
                if let Ok((FileHead { id, mime, policy }, content)) = link::split_file(&content)
                    && let Some(asked) = lock(&self.files).remove(&id)
                {
                    let _ = asked.send(mime.map(|mime| (content.to_vec(), mime, policy)));
                }
            }
            Kind::Errand => {
                if let Ok(errand) = link::parse::<Errand>(&content) {
                    match errand {
                        Errand::SignIn { url, port } => {
                            let link = Arc::downgrade(self);
                            std::thread::spawn(move || Self::sign_in(&link, url, port));
                        }
                        errand => self.here.errand(errand),
                    }
                }
            }
            Kind::Visit => {
                if let Ok(Answer { id, response }) = link::parse(&content)
                    && let Some(asked) = lock(&self.visits).remove(&id)
                {
                    let _ = asked.send(response);
                }
            }
            Kind::Menu => {
                if let Ok(nodes) = link::parse(&content) {
                    *lock(&self.menu) = nodes;
                    self.here.menu();
                }
            }
            Kind::Greeting | Kind::Connect => {}
        }
    }

    /// Waits at `port` for the browser that signs in at `url`, for the core of `link`.
    fn sign_in(link: &Weak<Self>, url: String, port: u16) {
        let say = |visit: &Visit| {
            let content = serde_json::to_vec(visit).ok()?;
            link.upgrade()?.send(Kind::Visit, &content).ok()
        };
        let listener = match TcpListener::bind(("127.0.0.1", port)) {
            Ok(listener) if port >= 1024 => listener,
            _ => {
                say(&Visit::Taken { port });
                return;
            }
        };
        let Some(round) = link
            .upgrade()
            .map(|link| link.signing.fetch_add(1, Ordering::SeqCst) + 1)
        else {
            return;
        };
        if say(&Visit::Waiting { port }).is_none() {
            return;
        }
        if let Some(link) = link.upgrade() {
            link.here.errand(Errand::OpenUrl { url });
        }
        let over = || {
            link.upgrade()
                .is_none_or(|link| link.signing.load(Ordering::SeqCst) != round)
        };
        visit::wait(&listener, over, |request| {
            let link = link.upgrade()?;
            let id = link.next.fetch_add(1, Ordering::Relaxed);
            let (tell, told) = mpsc::channel();
            lock(&link.visits).insert(id, tell);
            say(&Visit::Came { id, port, request })?;
            let response = told.recv_timeout(FILE_PATIENCE).ok();
            lock(&link.visits).remove(&id);
            response.filter(|response| !response.is_empty())
        });
    }

    fn tell(&self, outbound: Outbound) {
        let mut page = lock(&self.page);
        if page.as_ref().is_some_and(|deliver| !deliver(outbound)) {
            *page = None;
        }
    }

    fn lost(&self, words: &mpsc::Receiver<String>) {
        *lock(&self.running) = None;
        lock(&self.files).clear();
        lock(&self.visits).clear();
        let reason = words
            .recv_timeout(Duration::from_secs(1))
            .unwrap_or_default();
        tracing::warn!(host = self.reach.title, reason, "the link was lost");
        let params = json!({ "host": self.reach.title, "reason": reason });
        self.say(&Message::notification(LOST, params));
    }

    /// Says something to the page itself, in the core's stead.
    fn say(&self, message: &Message) {
        if let Ok(text) = encode(message) {
            self.tell(Outbound::Json(text));
        }
    }

    fn send(&self, kind: Kind, content: &[u8]) -> Result<()> {
        let mut running = lock(&self.running);
        match running.as_mut().and_then(|running| running.input.as_mut()) {
            Some(input) => link::write(input, kind, content),
            None => Err(Error::new("protocol.transport.closed")),
        }
    }

    /// Starts a session for the page, which gets what the core says through `deliver`.
    pub fn page(&self, deliver: impl Fn(Outbound) -> bool + Send + 'static) -> Result<()> {
        *lock(&self.page) = Some(Box::new(deliver));
        self.send(Kind::Connect, &[])
    }

    /// Passes a message of the page on; [`RECONNECT`] is answered here.
    pub fn message(self: &Arc<Self>, text: &str) -> Result<()> {
        // One that is none fails here, with an error the page can show.
        if let Message::Request { id, method, .. } = decode(text)?
            && method == RECONNECT
        {
            let link = Arc::clone(self);
            std::thread::spawn(move || {
                link.say(&match link.reconnect() {
                    Ok(()) => Message::ok(id, Value::Null),
                    Err(error) => Message::err(id, error),
                });
            });
            return Ok(());
        }
        self.send(Kind::Message, text.as_bytes())
    }

    /// Ends the connection, as a lost network does.
    pub fn cut(&self) {
        if let Some(running) = &mut *lock(&self.running) {
            let _ = running.child.kill();
        }
    }

    fn reconnect(self: &Arc<Self>) -> Result<()> {
        if lock(&self.running).is_none() {
            self.follow(connect(&self.reach, &self.start)?);
        }
        Ok(())
    }

    /// The main menu of the window.
    pub fn main_menu(&self) -> Vec<MenuNode> {
        lock(&self.menu).clone()
    }

    pub fn run_native(&self, action: &str) -> Result<()> {
        self.send(Kind::Menu, action.as_bytes())
    }

    /// The file of a plugin there; none when there is none.
    pub fn file(&self, path: &str) -> Option<File> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tell, told) = mpsc::channel();
        lock(&self.files).insert(id, tell);
        let asked = serde_json::to_vec(&FileAsked {
            id,
            path: path.to_string(),
        });
        let file = asked
            .ok()
            .filter(|asked| self.send(Kind::File, asked).is_ok())
            .and_then(|_| told.recv_timeout(FILE_PATIENCE).ok())
            .flatten();
        lock(&self.files).remove(&id);
        file
    }
}

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;
