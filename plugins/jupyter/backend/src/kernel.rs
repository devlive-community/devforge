//! A running kernel: its process, the connections to its channels, and which cell each of its
//! answers belongs to.

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use devforge_base::{Error, Result, programs};
use serde_json::{Value, json};

use crate::kernels;
use crate::message::{self, Message};
use crate::wire::{self, Reader, Writer};

const IP: &str = "127.0.0.1";
/// How long a kernel may take to start; the first start of an interpreter may be slow.
const START: Duration = Duration::from_secs(90);
/// How long between two looks at a kernel that starts.
const PAUSE: Duration = Duration::from_millis(50);
/// How often a starting kernel is asked whether it listens.
const AGAIN: Duration = Duration::from_millis(500);
/// How long a kernel asked to end may take.
const END: Duration = Duration::from_secs(3);
/// How long completions may take; a kernel that runs a cell answers only after it.
const COMPLETE: Duration = Duration::from_secs(3);
/// Tells a Python kernel's variables.
const VARIABLES: &str = include_str!("python/variables.py");
/// How much of what a kernel that did not start wrote is told.
const TOLD: usize = 2000;

/// What a kernel says of a cell, or of itself.
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    Busy(bool),
    /// It takes the cell now, giving it this number.
    Began {
        cell: String,
        count: Value,
    },
    /// An output, as notebooks keep it, and the name to change it by later.
    Output {
        cell: String,
        output: Value,
        display: Option<String>,
    },
    /// The output shown by this name is another now.
    Changed {
        output: Value,
        display: String,
    },
    /// What the cell showed goes; `wait` until it shows something new.
    Cleared {
        cell: String,
        wait: bool,
    },
    /// The program asks the user for a line.
    Asks {
        cell: String,
        prompt: String,
        secret: bool,
    },
    /// `ok`, `error` or `aborted`.
    Done {
        cell: String,
        status: String,
    },
    /// The process ended by itself.
    Gone,
}

type Listener = dyn Fn(Said) + Send + Sync;

#[derive(Debug)]
struct Run {
    cell: String,
    replied: Option<String>,
    idle: bool,
}

struct Shared {
    key: String,
    session: String,
    listener: Box<Listener>,
    runs: Mutex<HashMap<String, Run>>,
    replies: Mutex<HashMap<String, Sender<Value>>>,
    /// It is being stopped: its end is no news.
    ending: AtomicBool,
}

pub struct Kernel {
    shared: Arc<Shared>,
    child: Arc<Mutex<Child>>,
    folder: PathBuf,
    shell: Mutex<Writer>,
    /// Its answers are not waited for, but it has to stay open.
    control: Mutex<Writer>,
    input: Mutex<Writer>,
    published: Writer,
    /// What the kernel says of itself in answer to the first question.
    pub info: Value,
}

impl std::fmt::Debug for Kernel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kernel")
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn failed(reason: impl Into<String>) -> Error {
    Error::new("jupyter.kernel-failed").with("reason", reason.into())
}

fn io_failed(error: &io::Error) -> Error {
    failed(error.to_string())
}

/// `count` ports nothing listens on.
fn free_ports(count: usize) -> io::Result<Vec<u16>> {
    let listeners: Vec<TcpListener> = (0..count)
        .map(|_| TcpListener::bind((IP, 0)))
        .collect::<io::Result<_>>()?;
    let ports = listeners
        .iter()
        .map(|listener| Ok(listener.local_addr()?.port()));
    ports.collect()
}

/// A folder only the user can look into: who knows the key can run code as the user.
fn private_folder() -> io::Result<PathBuf> {
    let folder = std::env::temp_dir().join(format!("devforge-kernel-{}", message::random(8)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(&folder)?;
    }
    // The user's temporary folder is the user's alone there.
    #[cfg(not(unix))]
    std::fs::create_dir(&folder)?;
    Ok(folder)
}

/// The end of the file at `path`.
fn tail(path: &Path) -> String {
    let text = std::fs::read(path).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let text = text.trim();
    let from = text.len().saturating_sub(TOLD);
    let from = (from..=text.len()).find(|at| text.is_char_boundary(*at));
    text[from.unwrap_or(0)..].to_string()
}

/// `spec`'s program, told the connection in `file`, in `folder`.
fn command(spec: &kernels::Kernel, file: &Path, folder: &Path, log: File) -> Result<Command> {
    let file = file.display().to_string();
    let mut args = spec
        .argv
        .iter()
        .map(|arg| arg.replace("{connection_file}", &file));
    let program = args.next().ok_or_else(|| failed("argv"))?;
    let mut command = Command::new(program);
    command
        .args(args)
        .envs(&spec.env)
        // A kernel ends with the program that started it, however that ends.
        .env("JPY_PARENT_PID", std::process::id().to_string())
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    programs::on_search_path(&mut command);
    programs::quiet(&mut command);
    Ok(command)
}

struct Links {
    shell: (Reader, Writer),
    input: (Reader, Writer),
    control: (Reader, Writer),
    published: (Reader, Writer),
}

/// Connects to each of a kernel's `ports`; an error while it does not listen yet.
fn link(ports: &[u16], session: &str) -> io::Result<Links> {
    let mut published = wire::connect(IP, ports[1], "SUB", "")?;
    published.1.subscribe()?;
    Ok(Links {
        published,
        // Questions to the user come to whoever sent the cell, told by this name.
        shell: wire::connect(IP, ports[0], "DEALER", session)?,
        input: wire::connect(IP, ports[2], "DEALER", session)?,
        control: wire::connect(IP, ports[3], "DEALER", session)?,
    })
}

/// Calls `take` with each message on `reader` until the connection ends.
fn listen(shared: &Arc<Shared>, mut reader: Reader, take: fn(&Shared, Message)) {
    let shared = Arc::clone(shared);
    std::thread::spawn(move || {
        while let Ok(frames) = reader.receive() {
            if let Some(message) = message::decode(&shared.key, &frames) {
                take(&shared, message);
            }
        }
    });
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

impl Shared {
    fn cell(&self, parent: &str) -> Option<String> {
        Some(lock(&self.runs).get(parent)?.cell.clone())
    }

    /// Notes `change` of the run `id`; it is over once the kernel answered and is idle again,
    /// which come on two channels in any order.
    fn note(&self, id: &str, change: impl FnOnce(&mut Run)) {
        let done = {
            let mut runs = lock(&self.runs);
            let Some(run) = runs.get_mut(id) else {
                return;
            };
            change(run);
            let over = run.idle || run.replied.as_deref() == Some("aborted");
            if !over || run.replied.is_none() {
                return;
            }
            runs.remove(id)
        };
        if let Some(Run {
            cell,
            replied: Some(status),
            ..
        }) = done
        {
            (self.listener)(Said::Done { cell, status });
        }
    }

    fn answered(&self, message: Message) {
        let asked = lock(&self.replies).remove(&message.parent);
        if let Some(reply) = asked {
            let _ = reply.send(message.content);
        } else if message.kind == "execute_reply" {
            let status = text(&message.content["status"]);
            self.note(&message.parent, |run| run.replied = Some(status));
        }
    }

    fn asked(&self, message: Message) {
        if message.kind != "input_request" {
            return;
        }
        if let Some(cell) = self.cell(&message.parent) {
            (self.listener)(Said::Asks {
                cell,
                prompt: text(&message.content["prompt"]),
                secret: message.content["password"] == true,
            });
        }
    }

    fn published(&self, message: Message) {
        let Message {
            kind,
            parent,
            mut content,
            ..
        } = message;
        if kind == "status" {
            // What the IDE asks for itself is not the user's work.
            if self.cell(&parent).is_none() {
                return;
            }
            let state = text(&content["execution_state"]);
            if state == "idle" {
                self.note(&parent, |run| run.idle = true);
            }
            if state != "starting" {
                (self.listener)(Said::Busy(state == "busy"));
            }
            return;
        }
        let display = content["transient"]["display_id"]
            .as_str()
            .map(str::to_string);
        if kind == "update_display_data" {
            if let Some(display) = display {
                let output = json!({ "data": content["data"], "metadata": content["metadata"] });
                (self.listener)(Said::Changed { output, display });
            }
            return;
        }
        let Some(cell) = self.cell(&parent) else {
            return;
        };
        let said = match kind.as_str() {
            "execute_input" => Said::Began {
                cell,
                count: content["execution_count"].take(),
            },
            "clear_output" => Said::Cleared {
                cell,
                wait: content["wait"] == true,
            },
            "stream" | "display_data" | "execute_result" | "error" => {
                if let Some(content) = content.as_object_mut() {
                    content.remove("transient");
                    content.insert("output_type".into(), json!(kind));
                }
                Said::Output {
                    cell,
                    output: content,
                    display,
                }
            }
            _ => return,
        };
        (self.listener)(said);
    }
}

fn send(shared: &Shared, to: &Mutex<Writer>, kind: &str, content: &Value) -> io::Result<String> {
    let id = message::random(16);
    let frames = message::encode(&shared.key, &shared.session, &id, kind, content);
    lock(to).send(&frames)?;
    Ok(id)
}

/// Asks on the shell channel, for an answer other than a cell's.
fn ask(
    shared: &Shared,
    shell: &Mutex<Writer>,
    kind: &str,
    content: &Value,
) -> io::Result<(String, Receiver<Value>)> {
    let id = message::random(16);
    let (reply, answer) = channel();
    lock(&shared.replies).insert(id.clone(), reply);
    let frames = message::encode(&shared.key, &shared.session, &id, kind, content);
    lock(shell).send(&frames)?;
    Ok((id, answer))
}

fn ended(child: &Mutex<Child>) -> Option<ExitStatus> {
    lock(child).try_wait().ok().flatten()
}

impl Kernel {
    /// Starts `spec` in `folder` and waits until it answers. `cancelled` says when nobody wants
    /// it any more.
    pub fn start(
        spec: &kernels::Kernel,
        folder: &Path,
        cancelled: &dyn Fn() -> bool,
        listener: impl Fn(Said) + Send + Sync + 'static,
    ) -> Result<Self> {
        let own = private_folder().map_err(|e| io_failed(&e))?;
        let started = Self::start_in(&own, spec, folder, cancelled, Box::new(listener));
        if started.is_err() {
            let _ = std::fs::remove_dir_all(&own);
        }
        started
    }

    fn start_in(
        own: &Path,
        spec: &kernels::Kernel,
        folder: &Path,
        cancelled: &dyn Fn() -> bool,
        listener: Box<Listener>,
    ) -> Result<Self> {
        let ports = free_ports(5).map_err(|e| io_failed(&e))?;
        let shared = Arc::new(Shared {
            key: message::random(32),
            session: message::random(16),
            listener,
            runs: Mutex::default(),
            replies: Mutex::default(),
            ending: AtomicBool::new(false),
        });
        let connection = json!({
            "ip": IP, "transport": "tcp", "key": shared.key, "signature_scheme": "hmac-sha256",
            "shell_port": ports[0], "iopub_port": ports[1], "stdin_port": ports[2],
            "control_port": ports[3], "hb_port": ports[4], "kernel_name": spec.spec,
        });
        let (file, log) = (own.join("kernel.json"), own.join("log"));
        std::fs::write(&file, connection.to_string()).map_err(|e| io_failed(&e))?;
        let errors = File::create(&log).map_err(|e| io_failed(&e))?;
        let child = command(spec, &file, folder, errors)?
            .spawn()
            .map_err(|e| io_failed(&e))?;
        let child = Arc::new(Mutex::new(child));
        let connected = Self::greet(&shared, &child, &ports, cancelled);
        let (links, info) = connected.map_err(|error| {
            let mut child = lock(&child);
            let _ = child.kill();
            let _ = child.wait();
            let said = tail(&log);
            if error.is_cancelled() || said.is_empty() {
                error
            } else {
                failed(said)
            }
        })?;
        listen(&shared, links.input.0, |shared, message| {
            shared.asked(message)
        });
        let kernel = Self {
            shared,
            child,
            folder: own.to_path_buf(),
            shell: links.shell,
            control: Mutex::new(links.control.1),
            input: Mutex::new(links.input.1),
            published: links.published,
            info,
        };
        kernel.watch();
        Ok(kernel)
    }

    /// Connects once the kernel listens, and waits until it answers and is heard.
    fn greet(
        shared: &Arc<Shared>,
        child: &Mutex<Child>,
        ports: &[u16],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(Greeted, Value)> {
        let until = Instant::now() + START;
        let look = || {
            if cancelled() {
                return Err(Error::cancelled());
            }
            if let Some(status) = ended(child) {
                return Err(failed(status.to_string()));
            }
            if Instant::now() > until {
                return Err(Error::new("jupyter.kernel-silent"));
            }
            Ok(())
        };
        let links = loop {
            look()?;
            match link(ports, &shared.session) {
                Ok(links) => break links,
                Err(_) => std::thread::sleep(PAUSE),
            }
        };
        let Links {
            shell,
            input,
            control,
            published,
        } = links;
        listen(shared, shell.0, |shared, message| shared.answered(message));
        listen(shared, published.0, |shared, message| {
            shared.published(message)
        });
        let shell = Mutex::new(shell.1);
        let info = loop {
            look()?;
            let (id, answer) = ask(shared, &shell, "kernel_info_request", &json!({}))
                .map_err(|e| io_failed(&e))?;
            match answer.recv_timeout(AGAIN) {
                Ok(info) => break info,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => std::thread::sleep(PAUSE),
            }
            lock(&shared.replies).remove(&id);
        };
        let greeted = Greeted {
            shell,
            input,
            control,
            published: published.1,
        };
        Ok((greeted, info))
    }

    /// Tells when the process ends by itself.
    fn watch(&self) {
        let (shared, child) = (Arc::clone(&self.shared), Arc::clone(&self.child));
        std::thread::spawn(move || {
            while !shared.ending.load(Ordering::SeqCst) {
                if ended(&child).is_some() {
                    if !shared.ending.swap(true, Ordering::SeqCst) {
                        (shared.listener)(Said::Gone);
                    }
                    return;
                }
                std::thread::sleep(PAUSE * 4);
            }
        });
    }

    /// Has the kernel run `code` for `cell`, after what it was given before.
    pub fn run(&self, cell: &str, code: &str) -> Result<()> {
        let content = json!({
            "code": code, "silent": false, "store_history": true, "user_expressions": {},
            "allow_stdin": true, "stop_on_error": true,
        });
        let id = message::random(16);
        let run = Run {
            cell: cell.to_string(),
            replied: None,
            idle: false,
        };
        // Before it is sent: the answers may be faster than this thread.
        lock(&self.shared.runs).insert(id.clone(), run);
        let Shared { key, session, .. } = &*self.shared;
        let frames = message::encode(key, session, &id, "execute_request", &content);
        lock(&self.shell).send(&frames).map_err(|e| {
            lock(&self.shared.runs).remove(&id);
            io_failed(&e)
        })
    }

    /// The cells that run or wait.
    pub fn cells(&self) -> Vec<String> {
        let runs = lock(&self.shared.runs);
        runs.values().map(|run| run.cell.clone()).collect()
    }

    /// Whether cells are running or waiting.
    pub fn is_busy(&self) -> bool {
        !lock(&self.shared.runs).is_empty()
    }

    /// Answers what the program asked the user.
    pub fn answer(&self, line: &str) -> Result<()> {
        let sent = send(
            &self.shared,
            &self.input,
            "input_reply",
            &json!({ "value": line }),
        );
        sent.map(drop).map_err(|e| io_failed(&e))
    }

    /// What can be written at `offset` characters of `code`; none while a cell runs.
    pub fn complete(&self, code: &str, offset: usize) -> Option<Value> {
        if self.is_busy() {
            return None;
        }
        let content = json!({ "code": code, "cursor_pos": offset });
        let (id, answer) = ask(&self.shared, &self.shell, "complete_request", &content).ok()?;
        let answer = answer.recv_timeout(COMPLETE).ok();
        lock(&self.shared.replies).remove(&id);
        answer
    }

    /// The variables of a Python kernel; none while a cell runs.
    pub fn variables(&self) -> Option<Value> {
        if self.is_busy() {
            return None;
        }
        // JSON of ASCII text is a Python string too. Nothing stays in the user's namespace.
        let program = json!(VARIABLES).to_string();
        let tell = format!(
            "(lambda d: (__import__('builtins').exec({program}, d), d['said'])[1])({{'ns': globals()}})"
        );
        let content = json!({
            "code": "", "silent": true, "store_history": false,
            "user_expressions": { "said": tell }, "allow_stdin": false, "stop_on_error": false,
        });
        let (id, answer) = ask(&self.shared, &self.shell, "execute_request", &content).ok()?;
        let answer = answer.recv_timeout(COMPLETE).ok();
        lock(&self.shared.replies).remove(&id);
        let answer = answer?;
        let said = answer["user_expressions"]["said"]["data"]["text/plain"].as_str()?;
        let digits = said.trim_matches('\'').as_bytes();
        let (pairs, _) = digits.as_chunks::<2>();
        let bytes: Option<Vec<u8>> = pairs
            .iter()
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
            .collect();
        serde_json::from_slice(&bytes?).ok()
    }

    /// Stops the cell that runs, and with it those that wait.
    pub fn interrupt(&self) -> Result<()> {
        if cfg!(unix) {
            let pid = lock(&self.child).id().to_string();
            let status = Command::new("kill").args(["-INT", &pid]).status();
            return status.map(drop).map_err(|e| io_failed(&e));
        }
        let sent = send(&self.shared, &self.control, "interrupt_request", &json!({}));
        sent.map(drop).map_err(|e| io_failed(&e))
    }

    /// Ends it, asking first.
    pub fn stop(&self) {
        self.shared.ending.store(true, Ordering::SeqCst);
        let content = json!({ "restart": false });
        let asked = send(&self.shared, &self.control, "shutdown_request", &content).is_ok();
        let until = Instant::now() + END;
        while asked && ended(&self.child).is_none() && Instant::now() < until {
            std::thread::sleep(PAUSE);
        }
        let mut child = lock(&self.child);
        let _ = child.kill();
        let _ = child.wait();
    }
}

struct Greeted {
    shell: Mutex<Writer>,
    input: (Reader, Writer),
    control: (Reader, Writer),
    published: Writer,
}

impl Drop for Kernel {
    fn drop(&mut self) {
        self.stop();
        // The threads that listen end with their connections.
        lock(&self.shell).close();
        lock(&self.input).close();
        self.published.close();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

#[cfg(test)]
#[path = "kernel_test.rs"]
mod tests;
