//! The text of files that are not text, such as documents: what the AI reads of them. The
//! `fileEditor` of such a file says with `textModule` which UI module knows it; the module runs in a
//! window, where the plugin's viewer has all it needs.
//!
//! Every window hears `fileTexts/wanted {id, path, size, plugin, version, module}`. The first
//! to call `fileTexts/claim {id}` gets `true`, reads the file and ends with
//! `fileTexts/answer {id, text}`, or `{id, reason}` when there is none to give.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use devforge_base::{Error, Result};
use devforge_protocol::Router;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::file_editors::FileEditors;
use crate::sessions::{from_value, lock};

/// Sent to every window when a text is wanted.
pub const WANTED: &str = "fileTexts/wanted";
/// How long a window may take to say that it reads the file, and then to read it.
const CLAIM: Duration = Duration::from_secs(10);
const READ: Duration = Duration::from_secs(120);
/// The texts kept, so that a document read in parts is taken apart once.
const KEPT: usize = 8;

type Asker = dyn Fn(Value) + Send + Sync;

enum Told {
    Claimed,
    Done(std::result::Result<String, String>),
}

#[derive(Debug)]
struct Kept {
    path: PathBuf,
    size: u64,
    changed: Option<SystemTime>,
    /// The plugin and its version that read it.
    reader: String,
    text: Arc<str>,
}

#[derive(Default)]
struct Waiting {
    last: u64,
    /// Who waits for each text, and whether a window claimed it.
    asked: HashMap<u64, (Sender<Told>, bool)>,
}

pub struct FileTexts {
    editors: Arc<FileEditors>,
    ask: OnceLock<Box<Asker>>,
    waiting: Mutex<Waiting>,
    kept: Mutex<Vec<Kept>>,
    claim: Duration,
    read: Duration,
}

impl std::fmt::Debug for FileTexts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileTexts").finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct ClaimParams {
    id: u64,
}

#[derive(Deserialize)]
struct AnswerParams {
    id: u64,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    reason: Option<String>,
}

impl FileTexts {
    pub fn new(editors: Arc<FileEditors>) -> Self {
        Self {
            editors,
            ask: OnceLock::new(),
            waiting: Mutex::default(),
            kept: Mutex::default(),
            claim: CLAIM,
            read: READ,
        }
    }

    /// How the windows are asked; set once.
    pub fn set_ask(&self, ask: impl Fn(Value) + Send + Sync + 'static) {
        let _ = self.ask.set(Box::new(ask));
    }

    /// The text of the file at `path`; `None` when no plugin reads its kind. `stopped` says
    /// whether nobody waits any more. Errors: `file-text.failed` (`path`, `reason`),
    /// `file-text.no-window` (`path`), `file-text.timeout` (`path`), `file.unreadable`.
    pub fn of(&self, path: &Path, stopped: &dyn Fn() -> bool) -> Option<Result<Arc<str>>> {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        let def = self.editors.list().into_iter().find(|def| {
            def.payload.text.is_some() && def.payload.extensions.iter().any(|e| name.ends_with(e))
        })?;
        let about = match std::fs::metadata(path) {
            Ok(about) if about.is_file() => about,
            // Whoever asks says what is wrong with it.
            _ => return None,
        };
        let reader = format!("{} {}", def.plugin, def.version);
        let changed = about.modified().ok();
        let known = lock(&self.kept)
            .iter()
            .find(|kept| {
                kept.path == path
                    && kept.size == about.len()
                    && kept.changed == changed
                    && kept.reader == reader
            })
            .map(|kept| Arc::clone(&kept.text));
        if let Some(text) = known {
            return Some(Ok(text));
        }
        let wanted = json!({
            "path": path,
            "size": about.len(),
            "plugin": def.plugin,
            "version": def.version,
            "module": def.payload.text,
        });
        Some(self.wait(path, wanted, stopped).map(|text| {
            let text: Arc<str> = text.into();
            let mut kept = lock(&self.kept);
            kept.retain(|one| one.path != path);
            if kept.len() >= KEPT {
                kept.remove(0);
            }
            kept.push(Kept {
                path: path.to_path_buf(),
                size: about.len(),
                changed,
                reader,
                text: Arc::clone(&text),
            });
            text
        }))
    }

    fn wait(&self, path: &Path, mut wanted: Value, stopped: &dyn Fn() -> bool) -> Result<String> {
        let failed = |code: &'static str| Error::new(code).with("path", path.display().to_string());
        let Some(ask) = self.ask.get() else {
            return Err(failed("file-text.no-window"));
        };
        let (tell, told) = channel();
        let id = {
            let mut waiting = lock(&self.waiting);
            waiting.last += 1;
            let id = waiting.last;
            waiting.asked.insert(id, (tell, false));
            id
        };
        wanted["id"] = json!(id);
        ask(wanted);
        let answer = Self::next(&told, self.claim, stopped).and_then(|first| match first {
            Told::Claimed => Self::next(&told, self.read, stopped),
            done @ Told::Done(_) => Ok(done),
        });
        let claimed = lock(&self.waiting)
            .asked
            .remove(&id)
            .is_none_or(|(_, claimed)| claimed);
        match answer {
            Ok(Told::Done(Ok(text))) => Ok(text),
            Ok(Told::Done(Err(reason))) => Err(failed("file-text.failed").with("reason", reason)),
            Err(true) => Err(Error::cancelled()),
            _ if claimed => Err(failed("file-text.timeout")),
            _ => Err(failed("file-text.no-window")),
        }
    }

    /// What is told next, within `most`; `Err(true)` when `stopped`.
    fn next(
        told: &Receiver<Told>,
        most: Duration,
        stopped: &dyn Fn() -> bool,
    ) -> std::result::Result<Told, bool> {
        let step = Duration::from_millis(100);
        let mut left = most;
        loop {
            match told.recv_timeout(step.min(left)) {
                Ok(one) => return Ok(one),
                Err(RecvTimeoutError::Disconnected) => return Err(false),
                Err(RecvTimeoutError::Timeout) if stopped() => return Err(true),
                Err(RecvTimeoutError::Timeout) => {
                    left = left.saturating_sub(step);
                    if left.is_zero() {
                        return Err(false);
                    }
                }
            }
        }
    }

    /// Whether the window that asks is to read text `id`.
    fn claim(&self, id: u64) -> bool {
        match lock(&self.waiting).asked.get_mut(&id) {
            Some((tell, claimed)) if !*claimed => {
                *claimed = true;
                tell.send(Told::Claimed).is_ok()
            }
            _ => false,
        }
    }

    fn answer(&self, params: AnswerParams) {
        if let Some((tell, _)) = lock(&self.waiting).asked.get(&params.id) {
            // Nobody waits any more: nothing to tell.
            let _ = tell.send(Told::Done(
                params.text.ok_or(params.reason.unwrap_or_default()),
            ));
        }
    }

    /// Adds the `fileTexts/claim` and `fileTexts/answer` requests.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let texts = Arc::clone(self);
        router.request("fileTexts/claim", move |params, _context| {
            let params: ClaimParams = from_value(params)?;
            Ok(json!(texts.claim(params.id)))
        })?;
        let texts = Arc::clone(self);
        router.request("fileTexts/answer", move |params, _context| {
            texts.answer(from_value(params)?);
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "file_texts_test.rs"]
mod tests;
