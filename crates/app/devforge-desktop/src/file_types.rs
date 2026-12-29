//! How the user opens files of a kind, by the ending of their names (`editor.fileTypes`): as
//! text, as if they were files of another kind, by their bytes, or with the system's program.
//!
//! A file whose kind nothing knows is asked about when the user opens it: `document/open` with
//! `ask` fails with `document.unknown-kind {path, kind}`, and the page offers the choice, which
//! the setting then keeps. What names the kind is the ending (`.a`), or the whole name of a file
//! without one.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use devforge_base::path::{Treated, treat_as};
use devforge_base::{Error, Result};
use devforge_protocol::Router;
use serde::Serialize;
use serde_json::{Value, json};

use crate::sessions::to_value;
use crate::settings::SettingsService;

pub const SETTING: &str = "editor.fileTypes";

/// Endings of plain text no plugin needs to know.
const PLAIN: [&str; 26] = [
    ".txt",
    ".text",
    ".log",
    ".out",
    ".lock",
    ".cfg",
    ".conf",
    ".config",
    ".ini",
    ".env",
    ".csv",
    ".tsv",
    ".md",
    ".markdown",
    ".rst",
    ".adoc",
    ".svg",
    ".patch",
    ".diff",
    ".list",
    ".sample",
    ".example",
    ".tmpl",
    ".template",
    ".bak",
    ".orig",
];
const PICTURES: [&str; 8] = [
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".bmp", ".ico",
];

/// Endings of files that run when they are opened with the system's program for them.
const PROGRAMS: [&str; 34] = [
    ".app",
    ".appimage",
    ".bat",
    ".cmd",
    ".com",
    ".command",
    ".cpl",
    ".desktop",
    ".dmg",
    ".exe",
    ".hta",
    ".inf",
    ".jar",
    ".js",
    ".jse",
    ".lnk",
    ".msc",
    ".msi",
    ".pif",
    ".pkg",
    ".ps1",
    ".py",
    ".reg",
    ".scpt",
    ".scr",
    ".sh",
    ".terminal",
    ".tool",
    ".url",
    ".vbe",
    ".vbs",
    ".workflow",
    ".wsf",
    ".wsh",
];

/// A way to open files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opening {
    Text,
    Bytes,
    System,
    /// As files with this ending are.
    Like(String),
}

impl Opening {
    fn of(value: &str) -> Option<Self> {
        match value {
            "text" => Some(Self::Text),
            "bytes" => Some(Self::Bytes),
            "system" => Some(Self::System),
            like if like.starts_with('.') && like.len() > 1 => {
                Some(Self::Like(like.to_lowercase()))
            }
            _ => None,
        }
    }
}

/// What the kind of the file at `path` is called: its ending, or its whole name without one.
pub fn kind_of(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    Some(match name.rfind('.') {
        Some(at) if at > 0 && at + 1 < name.len() => name[at..].to_string(),
        _ => name,
    })
}

/// Whether opening the file at `path` with the system's program would run it.
pub fn runs(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path).is_ok_and(|about| about.permissions().mode() & 0o111 != 0) {
            return true;
        }
    }
    kind_of(path).is_some_and(|kind| PROGRAMS.contains(&kind.as_str()))
}

/// A kind of file others can be opened as.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Known {
    pub name: String,
    pub ending: String,
}

/// What the plugins know of files.
#[allow(missing_debug_implementations)]
pub struct Knowledge {
    /// Whether any of them knows the file at a path.
    pub knows: Box<dyn Fn(&Path) -> bool + Send + Sync>,
    pub kinds: Box<dyn Fn() -> Vec<Known> + Send + Sync>,
    /// Whether one shows the bytes of any file.
    pub bytes: Box<dyn Fn() -> bool + Send + Sync>,
}

pub struct FileTypes {
    settings: Arc<SettingsService>,
    knowledge: OnceLock<Knowledge>,
}

impl std::fmt::Debug for FileTypes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileTypes").finish_non_exhaustive()
    }
}

/// The names `value`, the setting, has treated as others.
fn treated(value: &Value) -> Vec<Treated> {
    let kinds = value.as_object().into_iter().flatten();
    kinds
        .filter_map(|(kind, way)| {
            let ending = match Opening::of(way.as_str()?)? {
                Opening::Text => ".txt".to_string(),
                Opening::Like(ending) => ending,
                Opening::Bytes | Opening::System => return None,
            };
            Some(Treated {
                kind: kind.to_lowercase(),
                ending,
            })
        })
        .collect()
}

impl FileTypes {
    pub fn new(settings: Arc<SettingsService>) -> Self {
        Self {
            settings,
            knowledge: OnceLock::new(),
        }
    }

    pub fn set_knowledge(&self, knowledge: Knowledge) {
        let _ = self.knowledge.set(knowledge);
    }

    /// Takes up what the setting says of kinds treated as others.
    pub fn refresh(&self) {
        let value = self.settings.settings().get(SETTING).unwrap_or_default();
        treat_as(treated(&value));
    }

    /// How the user opens files of the kind of the one at `path`, if they chose.
    pub fn chosen(&self, path: &Path) -> Option<Opening> {
        let value = self.settings.settings().get(SETTING)?;
        let kind = kind_of(path)?;
        let kinds = value.as_object()?;
        let (_, way) = kinds.iter().find(|(key, _)| key.to_lowercase() == kind)?;
        Opening::of(way.as_str()?)
    }

    fn known(&self, path: &Path) -> bool {
        // A name without an ending says too little to ask: most are text.
        let Some(kind) = kind_of(path).filter(|kind| kind.starts_with('.')) else {
            return true;
        };
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with('.'))
            || PLAIN.contains(&kind.as_str())
            || PICTURES.contains(&kind.as_str())
            || self.knowledge.get().is_none_or(|all| (all.knows)(path))
    }

    /// Fails with `document.unknown-kind` for a file whose kind neither the user nor anything
    /// installed knows, and with `document.outside` for one the user has another program open.
    pub fn ask(&self, path: &Path) -> Result<()> {
        let code = match self.chosen(path) {
            Some(Opening::System) => "document.outside",
            Some(_) => return Ok(()),
            None if self.known(path) => return Ok(()),
            None => "document.unknown-kind",
        };
        Err(Error::new(code)
            .with("path", path.display().to_string())
            .with("kind", kind_of(path).unwrap_or_default()))
    }

    /// Adds `fileTypes/list` → `{kinds: [{name, ending}], bytes}` to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        let this = Arc::clone(self);
        router.request("fileTypes/list", move |_params, _context| {
            let Some(all) = this.knowledge.get() else {
                return Ok(json!({ "kinds": [], "bytes": false }));
            };
            let mut kinds = (all.kinds)();
            kinds.sort();
            kinds.dedup_by(|a, b| a.ending == b.ending);
            Ok(json!({ "kinds": to_value(&kinds)?, "bytes": (all.bytes)() }))
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "file_types_test.rs"]
mod tests;
