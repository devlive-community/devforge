//! Scratch files: files to try something in that belong to no project. They are kept in one
//! folder of the application's data, the same for every project, until the user deletes them.
//!
//! Pages ask `scratches/list` → `[{path, name, preview, modifiedAt}]`, the last changed first,
//! `scratches/create {extension}` → `{path}` and `scratches/delete {path}`, which moves the
//! file to the system's trash.

use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::UNIX_EPOCH;

use devforge_base::path::canonical;
use devforge_base::{Error, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::documents::Documents;
use crate::projects::Shell;
use crate::sessions::{from_value, to_value};

/// How much of a file is read for its preview.
const PREVIEW_BYTES: u64 = 1024;
/// The longest preview, in characters.
const PREVIEW_CHARS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scratch {
    pub path: String,
    pub name: String,
    /// Its first line with something on it.
    pub preview: String,
    pub modified_at: u64,
}

#[derive(Debug)]
pub struct Scratches {
    dir: OnceLock<PathBuf>,
    documents: Arc<Documents>,
    shell: Arc<dyn Shell>,
}

fn io(code: &'static str, path: &Path, error: &std::io::Error) -> Error {
    Error::new(code)
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

fn preview(path: &Path) -> String {
    let mut bytes = Vec::new();
    if let Ok(file) = fs::File::open(path) {
        // What cannot be read has no preview.
        let _ = file.take(PREVIEW_BYTES).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| line.chars().take(PREVIEW_CHARS).collect())
        .unwrap_or_default()
}

impl Scratches {
    pub fn new(documents: Arc<Documents>, shell: Arc<dyn Shell>) -> Self {
        Self {
            dir: OnceLock::new(),
            documents,
            shell,
        }
    }

    /// Where the files are kept; set once.
    pub fn set_dir(&self, dir: PathBuf) {
        let _ = self.dir.set(dir);
    }

    fn dir(&self) -> Result<&Path> {
        self.dir
            .get()
            .map(PathBuf::as_path)
            .ok_or_else(|| Error::new("scratches.unavailable"))
    }

    pub fn list(&self) -> Result<Vec<Scratch>> {
        let listing = match fs::read_dir(self.dir()?) {
            Ok(listing) => listing,
            // None was made yet.
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(io("scratches.unreadable", self.dir()?, &error)),
        };
        let mut found: Vec<Scratch> = listing
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .map(|entry| Scratch {
                path: entry.path().display().to_string(),
                name: entry.file_name().to_string_lossy().into_owned(),
                preview: preview(&entry.path()),
                modified_at: entry
                    .metadata()
                    .and_then(|data| data.modified())
                    .ok()
                    .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                    .and_then(|since| u64::try_from(since.as_millis()).ok())
                    .unwrap_or(0),
            })
            .filter(|scratch| !scratch.name.starts_with('.'))
            .collect();
        found.sort_by(|a, b| (b.modified_at, &a.name).cmp(&(a.modified_at, &b.name)));
        Ok(found)
    }

    /// Makes an empty file with the ending `extension` under the first free name.
    pub fn create(&self, extension: &str) -> Result<PathBuf> {
        let extension = extension.trim().trim_start_matches('.');
        let valid = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if extension.is_empty() || extension.len() > 20 || !extension.chars().all(valid) {
            return Err(Error::new("scratches.extension-invalid").with("extension", extension));
        }
        let dir = self.dir()?;
        fs::create_dir_all(dir).map_err(|e| io("scratches.not-created", dir, &e))?;
        let mut number = 1usize;
        loop {
            let path = dir.join(match number {
                1 => format!("scratch.{extension}"),
                n => format!("scratch_{n}.{extension}"),
            });
            match fs::File::create_new(&path) {
                Ok(_) => return Ok(path),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => number += 1,
                Err(error) => return Err(io("scratches.not-created", &path, &error)),
            }
        }
    }

    /// Moves a scratch file to the trash; refused while it has unsaved changes.
    pub fn delete(&self, path: &Path) -> Result<()> {
        if path.parent() != Some(self.dir()?) || path.file_name().is_none() {
            return Err(Error::new("scratches.unknown").with("path", path.display().to_string()));
        }
        let shown = path.display().to_string();
        // Documents go by the real path of their file, which links may lead to.
        let file = canonical(path).map_err(|e| io("scratches.unreadable", path, &e))?;
        let open: Vec<_> = self
            .documents
            .open_documents()
            .into_iter()
            .filter(|document| canonical(Path::new(&document.path)).is_ok_and(|open| open == file))
            .collect();
        if open.iter().any(|document| document.dirty) {
            return Err(Error::new("files.unsaved").with("path", shown));
        }
        self.shell.trash(&[path.to_path_buf()])?;
        if !open.is_empty() {
            self.documents.deleted(&file);
        }
        Ok(())
    }

    /// Adds the `scratches/*` methods to `router`.
    pub fn serve(self: &Arc<Self>, router: &mut Router) -> Result<()> {
        #[derive(Deserialize)]
        struct CreateParams {
            extension: String,
        }
        #[derive(Deserialize)]
        struct PathParams {
            path: PathBuf,
        }
        let this = Arc::clone(self);
        router.request("scratches/list", move |_, _| to_value(&this.list()?))?;
        let this = Arc::clone(self);
        router.request("scratches/create", move |params, _| {
            let params: CreateParams = from_value(params)?;
            Ok(json!({ "path": this.create(&params.extension)? }))
        })?;
        let this = Arc::clone(self);
        router.request("scratches/delete", move |params, _| {
            let params: PathParams = from_value(params)?;
            this.delete(&params.path)?;
            Ok(Value::Null)
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "scratches_test.rs"]
mod tests;
