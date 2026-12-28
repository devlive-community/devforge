//! The pseudo terminals of every window.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use devforge_base::{Error, Result};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Serialize;
use serde_json::{Value, json};

use crate::shell::ShellCommand;

/// Output a terminal keeps for panels that show it again.
pub const SCROLLBACK_BYTES: usize = 512 * 1024;
/// Bytes read from a terminal at once.
const READ_CHUNK: usize = 32 * 1024;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// Sends an event (`window`, `topic`, `data`) to the panel of a window.
pub type Emit = Arc<dyn Fn(&str, &str, Value) + Send + Sync>;

/// A terminal as the panel sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    pub id: u64,
    pub title: String,
    pub cwd: String,
    /// The shell's exit code once it ended.
    pub exit_code: Option<u32>,
}

/// The kept output of a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replay {
    /// Base64.
    pub data: String,
    /// Bytes produced up to the end of `data`; later `output` events start here.
    pub offset: u64,
    pub exit_code: Option<u32>,
}

#[derive(Debug, Default)]
struct Output {
    scrollback: VecDeque<u8>,
    /// Bytes produced since the start.
    total: u64,
    exit_code: Option<u32>,
    /// Which output of any terminal was its last, counted from 1.
    last: u64,
}

struct Terminal {
    id: u64,
    window: String,
    title: String,
    cwd: PathBuf,
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    output: Mutex<Output>,
    /// Counts the output of all terminals, to know which said something last.
    outputs: Arc<AtomicU64>,
}

impl std::fmt::Debug for Terminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminal")
            .field("id", &self.id)
            .field("window", &self.window)
            .finish_non_exhaustive()
    }
}

impl Terminal {
    fn info(&self) -> TerminalInfo {
        TerminalInfo {
            id: self.id,
            title: self.title.clone(),
            cwd: self.cwd.display().to_string(),
            exit_code: lock(&self.output).exit_code,
        }
    }

    /// Keeps `bytes` and sends them on, in the order they were produced.
    fn produced(&self, bytes: &[u8], emit: &Emit) {
        let mut output = lock(&self.output);
        let offset = output.total;
        output.scrollback.extend(bytes);
        let excess = output.scrollback.len().saturating_sub(SCROLLBACK_BYTES);
        output.scrollback.drain(..excess);
        output.total += bytes.len() as u64;
        output.last = self.outputs.fetch_add(1, Ordering::Relaxed) + 1;
        // Sent under the lock, so a replay never overlaps an event it does not cover.
        emit(
            &self.window,
            "output",
            json!({ "id": self.id, "offset": offset, "data": STANDARD.encode(bytes) }),
        );
    }

    fn ended(&self, code: u32, emit: &Emit) {
        lock(&self.output).exit_code = Some(code);
        emit(&self.window, "exit", json!({ "id": self.id, "code": code }));
    }

    fn kill(&self) {
        // The shell may have ended already.
        let _ = lock(&self.killer).kill();
    }
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows: rows.max(1),
        cols: cols.max(1),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn io_error(id: u64) -> Error {
    Error::new("pty.io").with("pty", id.to_string())
}

/// Every window's terminals. Dropping them ends their shells.
pub struct Terminals {
    command: ShellCommand,
    emit: Emit,
    next: AtomicU64,
    outputs: Arc<AtomicU64>,
    terminals: Mutex<HashMap<u64, Arc<Terminal>>>,
}

impl std::fmt::Debug for Terminals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminals")
            .field("command", &self.command)
            .field("open", &lock(&self.terminals).len())
            .finish_non_exhaustive()
    }
}

impl Terminals {
    /// Terminals running `command`, sending their output with `emit`.
    pub fn with_emit(command: ShellCommand, emit: Emit) -> Self {
        Self {
            command,
            emit,
            next: AtomicU64::new(1),
            outputs: Arc::default(),
            terminals: Mutex::new(HashMap::new()),
        }
    }

    /// Terminals running `command`, sending their output to the panels through `host`.
    pub fn new(command: ShellCommand, host: devforge_process_sdk::Host) -> Self {
        Self::with_emit(
            command,
            Arc::new(move |window, topic, data| {
                // The IDE went away; the plugin is about to be stopped.
                let _ = host.emit(Some(window), topic, data);
            }),
        )
    }

    /// Terminal `id` of `window`; `pty.unknown` (`pty`) otherwise.
    fn get(&self, window: &str, id: u64) -> Result<Arc<Terminal>> {
        lock(&self.terminals)
            .get(&id)
            .filter(|terminal| terminal.window == window)
            .cloned()
            .ok_or_else(|| Error::new("pty.unknown").with("pty", id.to_string()))
    }

    /// Starts the shell for `window` in `cwd` if it is a folder, else in the home folder. With
    /// `scripts`, a folder to keep them in, it tells the panel about its commands (see
    /// [`ShellCommand::integrated`]).
    pub fn create(
        &self,
        window: &str,
        cwd: Option<PathBuf>,
        cols: u16,
        rows: u16,
        scripts: Option<&Path>,
    ) -> Result<TerminalInfo> {
        let command = scripts.map_or_else(
            || self.command.clone(),
            |folder| self.command.integrated(folder),
        );
        self.start(window, &command, self.command.title(), cwd, (cols, rows))
    }

    /// Starts `command` for `window` in a terminal called `title`, and tells the panel about it
    /// with the event `opened` (its [`TerminalInfo`]). The panel gives it its size.
    pub fn open(
        &self,
        window: &str,
        command: &ShellCommand,
        title: String,
        cwd: Option<PathBuf>,
    ) -> Result<TerminalInfo> {
        let info = self.start(window, command, title, cwd, (80, 24))?;
        (self.emit)(window, "opened", json!(info));
        Ok(info)
    }

    fn start(
        &self,
        window: &str,
        shell: &ShellCommand,
        title: String,
        cwd: Option<PathBuf>,
        (cols, rows): (u16, u16),
    ) -> Result<TerminalInfo> {
        let cwd = cwd
            .filter(|dir| dir.is_dir())
            .or_else(home)
            .unwrap_or_else(|| PathBuf::from("/"));
        let program = &shell.program;
        let failed = || Error::new("pty.spawn-failed").with("program", program.as_str());
        let pair = native_pty_system()
            .openpty(size(cols, rows))
            .map_err(|_| failed())?;
        let mut command = CommandBuilder::new(program);
        command.args(&shell.args);
        command.cwd(&cwd);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("TERM_PROGRAM", "DevForge");
        for (name, value) in &shell.env {
            command.env(name, value);
        }
        // Apps started from the desktop often have no locale; shells then mangle UTF-8.
        if std::env::var_os("LANG").is_none() && !cfg!(windows) {
            command.env("LANG", "en_US.UTF-8");
        }
        let mut child = pair.slave.spawn_command(command).map_err(|_| failed())?;
        // The shell holds the other end now; ours must close so its exit ends our reads.
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|_| failed())?;
        let writer = pair.master.take_writer().map_err(|_| failed())?;
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let terminal = Arc::new(Terminal {
            id,
            window: window.to_string(),
            title,
            cwd,
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            killer: Mutex::new(child.clone_killer()),
            output: Mutex::new(Output::default()),
            outputs: Arc::clone(&self.outputs),
        });
        let weak = Arc::downgrade(&terminal);
        let emit = Arc::clone(&self.emit);
        std::thread::Builder::new()
            .name(format!("terminal-{id}"))
            .spawn(move || {
                let mut buffer = vec![0; READ_CHUNK];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => match weak.upgrade() {
                            Some(terminal) => terminal.produced(&buffer[..read], &emit),
                            None => break,
                        },
                    }
                }
                let code = child.wait().map_or(1, |status| status.exit_code());
                if let Some(terminal) = weak.upgrade() {
                    terminal.ended(code, &emit);
                }
            })
            .map_err(|_| failed())?;
        let info = terminal.info();
        lock(&self.terminals).insert(id, terminal);
        Ok(info)
    }

    /// The terminals of `window`, oldest first.
    pub fn list(&self, window: &str) -> Vec<TerminalInfo> {
        let mut found: Vec<TerminalInfo> = lock(&self.terminals)
            .values()
            .filter(|terminal| terminal.window == window)
            .map(|terminal| terminal.info())
            .collect();
        found.sort_by_key(|info| info.id);
        found
    }

    /// The kept output of terminal `id`.
    pub fn replay(&self, window: &str, id: u64) -> Result<Replay> {
        let terminal = self.get(window, id)?;
        let output = lock(&terminal.output);
        let (front, back) = output.scrollback.as_slices();
        Ok(Replay {
            data: STANDARD.encode([front, back].concat()),
            offset: output.total,
            exit_code: output.exit_code,
        })
    }

    /// The title, columns and kept output of the terminal opened in `project` that said
    /// something last.
    pub fn latest(&self, project: &Path) -> Option<(String, usize, String)> {
        let open: Vec<Arc<Terminal>> = lock(&self.terminals).values().cloned().collect();
        let terminal = open
            .into_iter()
            .filter(|terminal| terminal.cwd.starts_with(project))
            .max_by_key(|terminal| (lock(&terminal.output).last, terminal.id))?;
        let columns = lock(&terminal.master)
            .get_size()
            .map_or(80, |size| usize::from(size.cols));
        let output = lock(&terminal.output);
        let (front, back) = output.scrollback.as_slices();
        let text = String::from_utf8_lossy(&[front, back].concat()).into_owned();
        Some((terminal.title.clone(), columns, text))
    }

    /// Types `data` into terminal `id`.
    pub fn write(&self, window: &str, id: u64, data: &str) -> Result<()> {
        let terminal = self.get(window, id)?;
        let mut writer = lock(&terminal.writer);
        writer
            .write_all(data.as_bytes())
            .and_then(|()| writer.flush())
            .map_err(|_| io_error(id))
    }

    pub fn resize(&self, window: &str, id: u64, cols: u16, rows: u16) -> Result<()> {
        let terminal = self.get(window, id)?;
        lock(&terminal.master)
            .resize(size(cols, rows))
            .map_err(|_| io_error(id))
    }

    /// Ends terminal `id`'s shell and forgets it.
    pub fn close(&self, window: &str, id: u64) -> Result<()> {
        let terminal = self.get(window, id)?;
        lock(&self.terminals).remove(&id);
        terminal.kill();
        Ok(())
    }

    /// Ends the terminals of a window that closed.
    pub fn window_closed(&self, window: &str) {
        let closed: Vec<Arc<Terminal>> = {
            let mut terminals = lock(&self.terminals);
            let ids: Vec<u64> = terminals
                .values()
                .filter(|terminal| terminal.window == window)
                .map(|terminal| terminal.id)
                .collect();
            ids.iter().filter_map(|id| terminals.remove(id)).collect()
        };
        for terminal in closed {
            terminal.kill();
        }
    }
}

impl Drop for Terminals {
    fn drop(&mut self) {
        for terminal in lock(&self.terminals).values() {
            terminal.kill();
        }
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

#[cfg(test)]
#[path = "terminals_test.rs"]
mod tests;
