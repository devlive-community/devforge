//! Terminals: shells running in pseudo terminals, each owned by the window that opened it.
//!
//! The output of a terminal is kept in a bounded scrollback, so a page that shows it again
//! (a tool window reopened, the page reloaded) gets it back before the live output. A page
//! reads output with the long-running `terminal/attach` request, which sends it as bulk bytes
//! and answers with the exit code once the shell ended; cancelling it only stops reading.
//! Closing a terminal, or the window it belongs to, ends its shell.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use devforge_base::{CancellationToken, Error, Result};
use devforge_protocol::Router;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::projects::Shell;
use crate::sessions::{from_value, lock, to_value};

/// Output a terminal keeps for pages that attach later.
pub const SCROLLBACK_BYTES: usize = 512 * 1024;
/// Bytes read from a terminal at once.
const READ_CHUNK: usize = 32 * 1024;
/// How often a waiting reader looks at its cancellation.
const POLL: Duration = Duration::from_millis(100);

/// What runs in a new terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommand {
    pub program: String,
    pub args: Vec<String>,
}

impl ShellCommand {
    /// The user's shell: `$SHELL` (as a login shell) on Unix, `%COMSPEC%` on Windows.
    pub fn user_default() -> Self {
        if cfg!(windows) {
            return Self {
                program: std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into()),
                args: Vec::new(),
            };
        }
        let program = std::env::var("SHELL")
            .ok()
            .filter(|shell| !shell.is_empty())
            .unwrap_or_else(|| {
                if cfg!(target_os = "macos") {
                    "/bin/zsh".into()
                } else {
                    "/bin/bash".into()
                }
            });
        let login = matches!(
            file_name(&program).as_str(),
            "bash" | "zsh" | "fish" | "ksh" | "sh"
        );
        Self {
            program,
            args: if login { vec!["-l".into()] } else { Vec::new() },
        }
    }
}

fn file_name(program: &str) -> String {
    Path::new(program)
        .file_stem()
        .map_or_else(|| program.to_string(), |n| n.to_string_lossy().into_owned())
}

/// A terminal as pages see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    pub id: u64,
    pub title: String,
    pub cwd: String,
    /// The shell's exit code once it ended.
    pub exit_code: Option<u32>,
}

#[derive(Debug, Default)]
struct Output {
    scrollback: VecDeque<u8>,
    /// Bytes produced since the start.
    total: u64,
    exit_code: Option<u32>,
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
    changed: Condvar,
}

impl std::fmt::Debug for Terminal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Terminal")
            .field("id", &self.id)
            .field("window", &self.window)
            .field("title", &self.title)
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

    fn produced(&self, bytes: &[u8]) {
        let mut output = lock(&self.output);
        output.scrollback.extend(bytes);
        let excess = output.scrollback.len().saturating_sub(SCROLLBACK_BYTES);
        output.scrollback.drain(..excess);
        output.total += bytes.len() as u64;
        drop(output);
        self.changed.notify_all();
    }

    fn ended(&self, code: u32) {
        lock(&self.output).exit_code = Some(code);
        self.changed.notify_all();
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

fn io_error(id: u64) -> impl FnOnce(std::io::Error) -> Error {
    move |_| Error::new("terminal.io").with("terminal", id.to_string())
}

/// The terminals of every window.
pub struct Terminals {
    shell: Arc<dyn Shell>,
    command: ShellCommand,
    next: AtomicU64,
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateParams {
    #[serde(default = "default_cols")]
    cols: u16,
    #[serde(default = "default_rows")]
    rows: u16,
    #[serde(default)]
    cwd: Option<PathBuf>,
}

fn default_cols() -> u16 {
    80
}

fn default_rows() -> u16 {
    24
}

#[derive(Debug, Deserialize)]
struct IdParams {
    id: u64,
}

#[derive(Debug, Deserialize)]
struct WriteParams {
    id: u64,
    data: String,
}

#[derive(Debug, Deserialize)]
struct ResizeParams {
    id: u64,
    cols: u16,
    rows: u16,
}

impl Terminals {
    /// Terminals running `command`, starting in the project of their window.
    pub fn new(shell: Arc<dyn Shell>, command: ShellCommand) -> Self {
        Self {
            shell,
            command,
            next: AtomicU64::new(1),
            terminals: Mutex::new(HashMap::new()),
        }
    }

    fn get(&self, window: &str, id: u64) -> Result<Arc<Terminal>> {
        lock(&self.terminals)
            .get(&id)
            .filter(|terminal| terminal.window == window)
            .cloned()
            .ok_or_else(|| Error::new("terminal.unknown").with("terminal", id.to_string()))
    }

    /// Starts a terminal for `window` in `cwd`, else its project, else the home folder.
    pub fn create(
        &self,
        window: &str,
        cwd: Option<PathBuf>,
        cols: u16,
        rows: u16,
    ) -> Result<TerminalInfo> {
        let cwd = cwd
            .filter(|dir| dir.is_dir())
            .or_else(|| self.shell.project_of(window))
            .or_else(home)
            .unwrap_or_else(|| PathBuf::from("/"));
        let program = &self.command.program;
        let failed = || Error::new("terminal.spawn-failed").with("program", program.as_str());
        let pair = native_pty_system()
            .openpty(size(cols, rows))
            .map_err(|_| failed())?;
        let mut command = CommandBuilder::new(program);
        command.args(&self.command.args);
        command.cwd(&cwd);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("TERM_PROGRAM", "DevForge");
        command.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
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
            title: file_name(program),
            cwd,
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            killer: Mutex::new(child.clone_killer()),
            output: Mutex::new(Output::default()),
            changed: Condvar::new(),
        });
        let weak = Arc::downgrade(&terminal);
        std::thread::Builder::new()
            .name(format!("devforge-terminal-{id}"))
            .spawn(move || {
                let mut buffer = vec![0; READ_CHUNK];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => match weak.upgrade() {
                            Some(terminal) => terminal.produced(&buffer[..read]),
                            None => break,
                        },
                    }
                }
                let code = child.wait().map_or(1, |status| status.exit_code());
                if let Some(terminal) = weak.upgrade() {
                    terminal.ended(code);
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

    /// Types `data` into the terminal.
    pub fn write(&self, window: &str, id: u64, data: &str) -> Result<()> {
        let terminal = self.get(window, id)?;
        let mut writer = lock(&terminal.writer);
        writer
            .write_all(data.as_bytes())
            .and_then(|()| writer.flush())
            .map_err(io_error(id))
    }

    pub fn resize(&self, window: &str, id: u64, cols: u16, rows: u16) -> Result<()> {
        let terminal = self.get(window, id)?;
        lock(&terminal.master)
            .resize(size(cols, rows))
            .map_err(|_| Error::new("terminal.io").with("terminal", id.to_string()))
    }

    /// Ends the terminal's shell and forgets it.
    pub fn close(&self, window: &str, id: u64) -> Result<()> {
        let terminal = self.get(window, id)?;
        lock(&self.terminals).remove(&id);
        terminal.kill();
        terminal.changed.notify_all();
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
            terminal.changed.notify_all();
        }
    }

    /// Hands the terminal's scrollback and then its live output to `send` until the shell
    /// ends (its exit code), the terminal is closed or `token` is cancelled (`None`).
    pub fn attach(
        &self,
        window: &str,
        id: u64,
        token: &CancellationToken,
        send: &mut dyn FnMut(Vec<u8>),
    ) -> Result<Option<u32>> {
        let terminal = self.get(window, id)?;
        // Output up to `sent` has been handed over.
        let mut sent = {
            let output = lock(&terminal.output);
            output.total - output.scrollback.len() as u64
        };
        loop {
            let mut output = lock(&terminal.output);
            while output.total == sent && output.exit_code.is_none() {
                if token.is_cancelled() || !lock(&self.terminals).contains_key(&id) {
                    return Ok(None);
                }
                output = terminal
                    .changed
                    .wait_timeout(output, POLL)
                    .map_or_else(|poisoned| poisoned.into_inner().0, |(guard, _)| guard);
            }
            let start = output.total - output.scrollback.len() as u64;
            let skip = usize::try_from(sent.saturating_sub(start)).unwrap_or(usize::MAX);
            let fresh: Vec<u8> = output.scrollback.iter().skip(skip).copied().collect();
            sent = output.total;
            let exit_code = output.exit_code;
            drop(output);
            if !fresh.is_empty() {
                send(fresh);
            }
            if exit_code.is_some() && lock(&terminal.output).total == sent {
                return Ok(exit_code);
            }
            if token.is_cancelled() {
                return Ok(None);
            }
        }
    }

    /// Adds the `terminal/*` methods of the session of `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("terminal/create", move |params, _| {
            let params: CreateParams = from_value(params)?;
            to_value(&this.create(&label, params.cwd, params.cols, params.rows)?)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("terminal/list", move |_, _| to_value(&this.list(&label)))?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("terminal/write", move |params, _| {
            let params: WriteParams = from_value(params)?;
            this.write(&label, params.id, &params.data)?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("terminal/resize", move |params, _| {
            let params: ResizeParams = from_value(params)?;
            this.resize(&label, params.id, params.cols, params.rows)?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("terminal/close", move |params, _| {
            let params: IdParams = from_value(params)?;
            this.close(&label, params.id)?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("terminal/attach", move |params, context| {
            let params: IdParams = from_value(params)?;
            let exit_code = this.attach(&label, params.id, &context.token, &mut |bytes| {
                // The page went away: cancellation follows and ends the loop.
                let _ = context.send_binary(bytes);
            })?;
            Ok(json!({ "exitCode": exit_code }))
        })?;
        Ok(())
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
