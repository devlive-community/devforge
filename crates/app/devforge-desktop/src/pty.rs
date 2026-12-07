//! Pseudo terminals: a capability the platform offers plugins. A plugin granted
//! `process = ["@shell"]` may start the user's shell in a pseudo terminal and type into it;
//! the platform knows nothing of how a plugin shows it.
//!
//! Each pseudo terminal belongs to the plugin and the window that started it. Its output is
//! kept in a bounded scrollback, so a panel that shows it again gets it back before the live
//! output. Output is read with the long-running `pty/attach` request, which sends it as bulk
//! bytes and answers with the exit code once the shell ended; cancelling it only stops
//! reading. Closing a pseudo terminal, its window, or withdrawing its plugin (disabled,
//! uninstalled, permission gone) ends its shell.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use devforge_base::{CancellationToken, Error, PluginId, Result};
use devforge_protocol::Router;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::projects::Shell;
use crate::sessions::{from_value, lock, to_value};

/// Output a pseudo terminal keeps for panels that attach later.
pub const SCROLLBACK_BYTES: usize = 512 * 1024;
/// Bytes read from a pseudo terminal at once.
const READ_CHUNK: usize = 32 * 1024;
/// How often a waiting reader looks at its cancellation.
const POLL: Duration = Duration::from_millis(100);

/// What runs in a new pseudo terminal.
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

/// A pseudo terminal as plugins see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PtyInfo {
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

struct Pty {
    id: u64,
    plugin: PluginId,
    window: String,
    title: String,
    cwd: PathBuf,
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    output: Mutex<Output>,
    changed: Condvar,
}

impl std::fmt::Debug for Pty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pty")
            .field("id", &self.id)
            .field("plugin", &self.plugin)
            .field("window", &self.window)
            .field("title", &self.title)
            .finish_non_exhaustive()
    }
}

impl Pty {
    fn info(&self) -> PtyInfo {
        PtyInfo {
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
    move |_| Error::new("pty.io").with("pty", id.to_string())
}

/// Whether a plugin may run the user's shell now.
pub type Permitted = Arc<dyn Fn(&PluginId) -> bool + Send + Sync>;

/// The pseudo terminals of every window.
pub struct Ptys {
    shell: Arc<dyn Shell>,
    command: ShellCommand,
    permitted: Permitted,
    next: AtomicU64,
    ptys: Mutex<HashMap<u64, Arc<Pty>>>,
}

impl std::fmt::Debug for Ptys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ptys")
            .field("command", &self.command)
            .field("open", &lock(&self.ptys).len())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateParams {
    plugin: PluginId,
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
struct PluginParams {
    plugin: PluginId,
}

#[derive(Debug, Deserialize)]
struct IdParams {
    plugin: PluginId,
    id: u64,
}

#[derive(Debug, Deserialize)]
struct WriteParams {
    plugin: PluginId,
    id: u64,
    data: String,
}

#[derive(Debug, Deserialize)]
struct ResizeParams {
    plugin: PluginId,
    id: u64,
    cols: u16,
    rows: u16,
}

impl Ptys {
    /// Pseudo terminals running `command`, starting in the project of their window, for the
    /// plugins `permitted` allows.
    pub fn new(shell: Arc<dyn Shell>, command: ShellCommand, permitted: Permitted) -> Self {
        Self {
            shell,
            command,
            permitted,
            next: AtomicU64::new(1),
            ptys: Mutex::new(HashMap::new()),
        }
    }

    /// `pty.not-permitted` (`plugin`) unless the plugin may run the user's shell.
    fn check(&self, plugin: &PluginId) -> Result<()> {
        if (self.permitted)(plugin) {
            Ok(())
        } else {
            Err(Error::new("pty.not-permitted").with("plugin", plugin.as_str()))
        }
    }

    /// The pseudo terminal `id` of `plugin` in `window`; `pty.unknown` (`pty`) otherwise.
    fn get(&self, plugin: &PluginId, window: &str, id: u64) -> Result<Arc<Pty>> {
        self.check(plugin)?;
        lock(&self.ptys)
            .get(&id)
            .filter(|pty| pty.window == window && &pty.plugin == plugin)
            .cloned()
            .ok_or_else(|| Error::new("pty.unknown").with("pty", id.to_string()))
    }

    /// Starts the user's shell for `plugin` in `window`, in `cwd`, else the window's project,
    /// else the home folder.
    pub fn create(
        &self,
        plugin: &PluginId,
        window: &str,
        cwd: Option<PathBuf>,
        cols: u16,
        rows: u16,
    ) -> Result<PtyInfo> {
        self.check(plugin)?;
        let cwd = cwd
            .filter(|dir| dir.is_dir())
            .or_else(|| self.shell.project_of(window))
            .or_else(home)
            .unwrap_or_else(|| PathBuf::from("/"));
        let program = &self.command.program;
        let failed = || Error::new("pty.spawn-failed").with("program", program.as_str());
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
        let terminal = Arc::new(Pty {
            id,
            plugin: plugin.clone(),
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
            .name(format!("devforge-pty-{id}"))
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
        lock(&self.ptys).insert(id, terminal);
        Ok(info)
    }

    /// The pseudo terminals of `plugin` in `window`, oldest first.
    pub fn list(&self, plugin: &PluginId, window: &str) -> Result<Vec<PtyInfo>> {
        self.check(plugin)?;
        let mut found: Vec<PtyInfo> = lock(&self.ptys)
            .values()
            .filter(|terminal| terminal.window == window && &terminal.plugin == plugin)
            .map(|terminal| terminal.info())
            .collect();
        found.sort_by_key(|info| info.id);
        Ok(found)
    }

    /// Types `data` into the pseudo terminal.
    pub fn write(&self, plugin: &PluginId, window: &str, id: u64, data: &str) -> Result<()> {
        let terminal = self.get(plugin, window, id)?;
        let mut writer = lock(&terminal.writer);
        writer
            .write_all(data.as_bytes())
            .and_then(|()| writer.flush())
            .map_err(io_error(id))
    }

    pub fn resize(
        &self,
        plugin: &PluginId,
        window: &str,
        id: u64,
        cols: u16,
        rows: u16,
    ) -> Result<()> {
        let terminal = self.get(plugin, window, id)?;
        lock(&terminal.master)
            .resize(size(cols, rows))
            .map_err(|_| Error::new("pty.io").with("pty", id.to_string()))
    }

    /// Ends the pseudo terminal's shell and forgets it.
    pub fn close(&self, plugin: &PluginId, window: &str, id: u64) -> Result<()> {
        let terminal = self.get(plugin, window, id)?;
        lock(&self.ptys).remove(&id);
        terminal.kill();
        terminal.changed.notify_all();
        Ok(())
    }

    /// Ends the pseudo terminals `ended` picks.
    fn end(&self, ended: impl Fn(&Pty) -> bool) {
        let closed: Vec<Arc<Pty>> = {
            let mut terminals = lock(&self.ptys);
            let ids: Vec<u64> = terminals
                .values()
                .filter(|terminal| ended(terminal))
                .map(|terminal| terminal.id)
                .collect();
            ids.iter().filter_map(|id| terminals.remove(id)).collect()
        };
        for terminal in closed {
            terminal.kill();
            terminal.changed.notify_all();
        }
    }

    /// Ends the pseudo terminals of a window that closed.
    pub fn window_closed(&self, window: &str) {
        self.end(|pty| pty.window == window);
    }

    /// Ends the pseudo terminals of plugins that may no longer run the shell (disabled,
    /// uninstalled, permission gone).
    pub fn plugins_changed(&self) {
        self.end(|pty| !(self.permitted)(&pty.plugin));
    }

    /// Hands the pseudo terminal's scrollback and then its live output to `send` until the shell
    /// ends (its exit code), the terminal is closed or `token` is cancelled (`None`).
    pub fn attach(
        &self,
        plugin: &PluginId,
        window: &str,
        id: u64,
        token: &CancellationToken,
        send: &mut dyn FnMut(Vec<u8>),
    ) -> Result<Option<u32>> {
        let terminal = self.get(plugin, window, id)?;
        // Output up to `sent` has been handed over.
        let mut sent = {
            let output = lock(&terminal.output);
            output.total - output.scrollback.len() as u64
        };
        loop {
            let mut output = lock(&terminal.output);
            while output.total == sent && output.exit_code.is_none() {
                if token.is_cancelled() || !lock(&self.ptys).contains_key(&id) {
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

    /// Adds the `pty/*` methods of the session of `window` to `router`. Every call names the
    /// plugin making it.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("pty/create", move |params, _| {
            let p: CreateParams = from_value(params)?;
            to_value(&this.create(&p.plugin, &label, p.cwd, p.cols, p.rows)?)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("pty/list", move |params, _| {
            let p: PluginParams = from_value(params)?;
            to_value(&this.list(&p.plugin, &label)?)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("pty/write", move |params, _| {
            let p: WriteParams = from_value(params)?;
            this.write(&p.plugin, &label, p.id, &p.data)?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("pty/resize", move |params, _| {
            let p: ResizeParams = from_value(params)?;
            this.resize(&p.plugin, &label, p.id, p.cols, p.rows)?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("pty/close", move |params, _| {
            let p: IdParams = from_value(params)?;
            this.close(&p.plugin, &label, p.id)?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("pty/attach", move |params, context| {
            let p: IdParams = from_value(params)?;
            let exit_code = this.attach(&p.plugin, &label, p.id, &context.token, &mut |bytes| {
                // The page went away: cancellation follows and ends the loop.
                let _ = context.send_binary(bytes);
            })?;
            Ok(json!({ "exitCode": exit_code }))
        })?;
        Ok(())
    }
}

impl Drop for Ptys {
    fn drop(&mut self) {
        for terminal in lock(&self.ptys).values() {
            terminal.kill();
        }
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

#[cfg(test)]
#[path = "pty_test.rs"]
mod tests;
