//! The Logs plugin: a log file in the Logs window, whatever its size, by level and text, as it
//! grows. The file stays on disk ([`log`]); a thread per open file reads on and looks for what
//! the filter shows.
//!
//! The window (`ui/logs/index.js`) calls, one file at a time:
//!
//! - `open {path}` → the state; the file open before is let go of;
//! - `filter {least, text, regex, matchCase, line?}` → `{state, place}`: `place` is where `line`
//!   of the file is among the lines shown as far as they are known;
//! - `rows {from, count}` → `{version, rows: [{line, level, text, cut}]}`;
//! - `close`.
//!
//! It hears [`CHANGED`] with the state, `{version, path, name, lines, shown, read, size, done,
//! error?}`: `version` is another one when the rows known so far no longer count.

pub mod level;
pub mod log;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Host, Plugin, PluginMutex, UiCaller};
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::level::Level;
use crate::log::{Filter, Log};

/// The topic the window hears on when the file or what is shown of it changed.
pub const CHANGED: &str = "changed";
/// The event of a window that closed (`{window}`).
const WINDOW_CLOSED: &str = "platform.window.closed";
/// How long a file is left alone once it is read to its end.
const REST: Duration = Duration::from_millis(400);
/// The least time between two notices while there is much to read.
const NOTICE_EVERY: Duration = Duration::from_millis(150);
/// Rows handed out at once.
const MOST_ROWS: usize = 1000;

/// What the window knows of its file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct State {
    pub version: u64,
    pub path: PathBuf,
    pub name: String,
    pub lines: usize,
    pub shown: usize,
    pub read: u64,
    pub size: u64,
    /// Whether all there is was read and looked through.
    pub done: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
}

#[derive(Debug)]
struct Shown {
    log: Log,
    version: u64,
    error: Option<Error>,
}

impl Shown {
    fn state(&self) -> State {
        let path = &self.log.path;
        let size = std::fs::metadata(path).map_or(0, |m| m.len());
        State {
            version: self.version,
            path: path.clone(),
            name: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            lines: self.log.lines(),
            shown: self.log.shown(),
            read: self.log.read(),
            size,
            done: self.log.filtered() && self.log.settled(),
            error: self
                .error
                .as_ref()
                .map(|e| json!({ "code": e.code(), "params": e.params() })),
        }
    }

    /// Reads and looks on; whether anything came of it.
    fn step(&mut self) -> bool {
        let before = self.log.read();
        let failed = self.error.is_some();
        let outcome = self.log.grow().and_then(|grew| {
            if self.log.read() < before {
                self.version += 1;
            }
            Ok(self.log.look()? || grew)
        });
        match outcome {
            Ok(moved) => {
                self.error = None;
                moved || failed
            }
            Err(error) => {
                self.error = Some(error);
                !failed
            }
        }
    }
}

#[derive(Debug)]
struct Open {
    shown: PluginMutex<Shown>,
    closed: AtomicBool,
}

#[derive(Debug, Deserialize)]
struct OpenArgs {
    path: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FilterArgs {
    least: Level,
    text: String,
    #[serde(default)]
    regex: bool,
    #[serde(default)]
    match_case: bool,
    #[serde(default)]
    line: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct RowsArgs {
    from: usize,
    count: usize,
}

fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T> {
    serde_json::from_value(params)
        .map_err(|e| Error::new("logs.bad-request").with("reason", e.to_string()))
}

fn filter_of(args: &FilterArgs) -> Result<Option<Filter>> {
    let text = if args.text.is_empty() {
        None
    } else {
        let pattern = if args.regex {
            args.text.clone()
        } else {
            regex::escape(&args.text)
        };
        let built = RegexBuilder::new(&pattern)
            .case_insensitive(!args.match_case)
            .build()
            .map_err(|_| Error::new("logs.bad-pattern"))?;
        Some(built)
    };
    Ok(
        (text.is_some() || args.least > Level::None).then_some(Filter {
            least: args.least,
            text,
        }),
    )
}

/// The plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct LogsPlugin {
    /// The file each window looks at.
    open: PluginMutex<HashMap<String, Arc<Open>>>,
}

impl LogsPlugin {
    fn of(&self, window: &str) -> Result<Arc<Open>> {
        self.open
            .lock()
            .get(window)
            .cloned()
            .ok_or_else(|| Error::new("logs.closed"))
    }

    fn close(&self, window: &str) {
        if let Some(open) = self.open.lock().remove(window) {
            open.closed.store(true, Ordering::Relaxed);
        }
    }

    /// Opens the file at `path` for `window` and follows it, telling `host`.
    pub fn open(&self, host: Option<Host>, window: &str, path: &Path) -> Result<State> {
        let mut shown = Shown {
            log: Log::open(path)?,
            version: 0,
            error: None,
        };
        // A small file is there at once.
        shown.step();
        let state = shown.state();
        let open = Arc::new(Open {
            shown: PluginMutex::new(shown),
            closed: AtomicBool::new(false),
        });
        self.close(window);
        self.open
            .lock()
            .insert(window.to_string(), Arc::clone(&open));
        let window = window.to_string();
        std::thread::Builder::new()
            .name("follow".into())
            .spawn(move || follow(&open, host.as_ref(), &window))
            .map_err(|e| Error::new("logs.unreadable").with("reason", e.to_string()))?;
        Ok(state)
    }

    pub fn handle(
        &self,
        host: Option<Host>,
        window: &str,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        match method {
            "open" => {
                let args: OpenArgs = parse(params)?;
                Ok(json!(self.open(host, window, &args.path)?))
            }
            "filter" => {
                let args: FilterArgs = parse(params)?;
                let filter = filter_of(&args)?;
                let open = self.of(window)?;
                let mut shown = open.shown.lock();
                shown.log.filter(filter);
                shown.version += 1;
                shown.log.look()?;
                let place = args.line.map(|line| shown.log.place_of(line));
                Ok(json!({ "state": shown.state(), "place": place }))
            }
            "rows" => {
                let args: RowsArgs = parse(params)?;
                let open = self.of(window)?;
                let mut shown = open.shown.lock();
                let rows = shown.log.rows(args.from, args.count.min(MOST_ROWS))?;
                Ok(json!({ "version": shown.version, "rows": rows }))
            }
            "close" => {
                self.close(window);
                Ok(Value::Null)
            }
            _ => Err(Error::new("logs.bad-request").with("reason", method)),
        }
    }
}

/// Reads on until the file is let go of, and tells the window what came.
fn follow(open: &Open, host: Option<&Host>, window: &str) {
    let mut told = Instant::now();
    let mut news = true;
    while !open.closed.load(Ordering::Relaxed) {
        // Let go of between two pieces, so rows are answered while a large file is read.
        let (moved, state) = {
            let mut shown = open.shown.lock();
            let moved = shown.step();
            news |= moved;
            let now = news && (!moved || told.elapsed() >= NOTICE_EVERY);
            (moved, now.then(|| shown.state()))
        };
        if let Some(state) = state {
            if let Some(host) = host
                && host.emit(Some(window), CHANGED, json!(state)).is_err()
            {
                return;
            }
            told = Instant::now();
            news = false;
        }
        if moved {
            std::thread::yield_now();
        } else {
            std::thread::sleep(REST);
        }
    }
}

impl Plugin for LogsPlugin {
    fn event(&self, _cx: &Cx, topic: &str, event: Value) {
        if topic == WINDOW_CLOSED
            && let Some(window) = event["window"].as_str()
        {
            self.close(window);
        }
    }

    fn ui_request(&self, cx: &Cx, caller: &UiCaller, method: &str, params: Value) -> Result<Value> {
        self.handle(Some(cx.host().clone()), &caller.window, method, params)
    }
}

#[cfg(test)]
#[path = "lib_test.rs"]
mod tests;
