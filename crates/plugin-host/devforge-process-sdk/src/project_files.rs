//! The files of one kind in the projects a plugin is asked about, for language services that
//! look at all of them: found by name, read once as long as they stay the same, and taken from
//! the editor where it has them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use serde_json::json;

use crate::Cx;
use crate::roots::{MAX_FOLDERS, SKIPPED};

/// A larger file is generated, or data.
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_FILES: usize = 5000;
/// How long a list of a project's files is used before its folders are looked in again.
const LISTED: Duration = Duration::from_secs(5);

/// Texts of files by path.
pub type Texts = HashMap<PathBuf, String>;
/// When a file was changed, and its length.
type Stamp = (SystemTime, u64);

/// The files whose names `accepts` takes, each read into a `T`.
pub struct ProjectFiles<T> {
    accepts: fn(&str) -> bool,
    make: fn(&Path, &str) -> T,
    listed: Mutex<HashMap<PathBuf, (Instant, Vec<PathBuf>)>>,
    read: Mutex<HashMap<PathBuf, (Stamp, Arc<T>)>>,
    /// The project each folder asked about is in.
    roots: Mutex<HashMap<PathBuf, PathBuf>>,
}

impl<T> std::fmt::Debug for ProjectFiles<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectFiles")
            .field("read", &lock(&self.read).len())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

impl<T> ProjectFiles<T> {
    pub fn new(accepts: fn(&str) -> bool, make: fn(&Path, &str) -> T) -> Self {
        Self {
            accepts,
            make,
            listed: Mutex::default(),
            read: Mutex::default(),
            roots: Mutex::default(),
        }
    }

    /// Whether the file at `path` is one of these, by its name.
    pub fn is_one(&self, path: &Path) -> bool {
        path.file_name()
            .is_some_and(|name| (self.accepts)(&name.to_string_lossy()))
    }

    /// The files in and below `root`, sorted. Hidden folders and build output are not looked
    /// in, and links are not followed.
    pub fn list(&self, root: &Path) -> Vec<PathBuf> {
        if let Some((at, paths)) = lock(&self.listed).get(root)
            && at.elapsed() < LISTED
        {
            return paths.clone();
        }
        let mut found = Vec::new();
        let mut pending = vec![root.to_path_buf()];
        let mut looked = 0;
        while let Some(folder) = pending.pop() {
            looked += 1;
            if looked > MAX_FOLDERS || found.len() >= MAX_FILES {
                break;
            }
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if kind.is_dir() {
                    if !name.starts_with('.') && !SKIPPED.contains(&name.as_ref()) {
                        pending.push(entry.path());
                    }
                } else if kind.is_file() && (self.accepts)(&name) {
                    found.push(entry.path());
                }
            }
        }
        found.sort();
        found.truncate(MAX_FILES);
        let kept = (Instant::now(), found.clone());
        lock(&self.listed).insert(root.to_path_buf(), kept);
        found
    }

    /// The file at `path`, read again only when it changed.
    pub fn load(&self, path: &Path) -> Option<Arc<T>> {
        let data = std::fs::metadata(path).ok()?;
        if data.len() > MAX_BYTES || !data.is_file() {
            return None;
        }
        let changed = data.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let stamp = (changed, data.len());
        if let Some((then, read)) = lock(&self.read).get(path)
            && *then == stamp
        {
            return Some(Arc::clone(read));
        }
        let bytes = std::fs::read(path).ok()?;
        let read = Arc::new((self.make)(path, &String::from_utf8_lossy(&bytes)));
        lock(&self.read).insert(path.to_path_buf(), (stamp, Arc::clone(&read)));
        Some(read)
    }

    /// The file at `path` with the text `text`, then the others in and below `root`; those in
    /// `unsaved` as it has them.
    pub fn all(
        &self,
        root: Option<&Path>,
        path: &Path,
        text: &str,
        unsaved: &Texts,
    ) -> Vec<Arc<T>> {
        let mut files = vec![Arc::new((self.make)(path, text))];
        let others = root.map(|root| self.list(root)).unwrap_or_default();
        let others = others.iter().filter(|other| *other != path);
        files.extend(others.filter_map(|other| match unsaved.get(other) {
            Some(text) => Some(Arc::new((self.make)(other, text))),
            None => self.load(other),
        }));
        files
    }

    /// The open project `path` is in, the nearest.
    pub fn root(&self, cx: &Cx, path: &Path) -> Option<PathBuf> {
        let folder = path.parent()?;
        if let Some(root) = lock(&self.roots).get(folder) {
            return Some(root.clone());
        }
        let opened = |folder: &&Path| {
            cx.request("workspace/get", json!({ "project": folder }))
                .is_ok_and(|project| !project.is_null())
        };
        let root = folder.ancestors().find(opened)?.to_path_buf();
        lock(&self.roots).insert(folder.to_path_buf(), root.clone());
        Some(root)
    }

    /// What editors have of these files, but of the one at `but`: it may differ from the disk.
    pub fn unsaved(&self, cx: &Cx, but: &Path) -> Texts {
        let mut texts = Texts::new();
        for path in cx.host().open_documents().unwrap_or_default() {
            if self.is_one(&path)
                && path != but
                && let Ok(Some(text)) = cx.host().editor_text(&path)
            {
                texts.insert(path, text);
            }
        }
        texts
    }
}

#[cfg(test)]
#[path = "project_files_test.rs"]
mod tests;
