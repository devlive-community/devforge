//! Comparing two folders: which files only one of them has and which differ, and copying files
//! from one to the other.
//!
//! `folders/compare {left, right, all}` → `{entries: [{path, left?, right?}], compared,
//! truncated}`: the files that are not the same, by their path in both with `/`, and the size
//! each has where it is there. Without `all`, folders of dependencies and build output are left
//! out; those of version control and links always are. It stops when the request is cancelled.
//!
//! `folders/copy {paths, to: left|right}` and `folders/picture {path, side}` → `{type, data}` are
//! about the two folders the window compared last.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use devforge_base::path::canonical;
use devforge_base::{CancellationToken, Error, Result};
use devforge_protocol::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::documents::Documents;
use crate::files::{MAX_IMAGE_BYTES, picture_type};
use crate::project_scan::SKIPPED;
use crate::sessions::{from_value, to_value};

/// Files looked at in one folder, at most.
const MAX_FILES: usize = 200_000;
/// Files told, at most: more are no list anyone reads.
const MAX_ENTRIES: usize = 5_000;

/// Version control's own folders, and what systems leave behind.
const NEVER: &[&str] = &[".git", ".hg", ".svn", ".DS_Store", "Thumbs.db"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    Right,
}

/// A file that is not the same in both folders; its size where it is there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right: Option<u64>,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Comparison {
    pub entries: Vec<Entry>,
    /// How many files there are in either.
    pub compared: usize,
    /// Whether some that differ, or some files, were left out.
    pub truncated: bool,
}

#[derive(Debug)]
pub struct FolderComparisons {
    documents: Arc<Documents>,
    /// The two folders each window compared last.
    last: Mutex<HashMap<String, (PathBuf, PathBuf)>>,
}

fn failed(code: &'static str, path: &Path, error: &std::io::Error) -> Error {
    Error::new(code)
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

fn cancelled() -> Error {
    Error::new("folders.cancelled")
}

/// The files under `root` with their sizes, by their path in it; whether there are more.
fn files_in(
    root: &Path,
    all: bool,
    token: &CancellationToken,
) -> Result<(BTreeMap<String, u64>, bool)> {
    let mut found = BTreeMap::new();
    let mut folders = vec![(root.to_path_buf(), String::new())];
    while let Some((folder, prefix)) = folders.pop() {
        if token.is_cancelled() {
            return Err(cancelled());
        }
        let listing = match fs::read_dir(&folder) {
            Ok(listing) => listing,
            Err(error) => return Err(failed("folders.unreadable", &folder, &error)),
        };
        for entry in listing.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if NEVER.contains(&name.as_str()) || devforge_vfs::half_saved(&name) {
                continue;
            }
            let path = format!("{prefix}{name}");
            if kind.is_dir() {
                if all || !SKIPPED.contains(&name.as_str()) {
                    folders.push((entry.path(), format!("{path}/")));
                }
            } else if kind.is_file() {
                if found.len() == MAX_FILES {
                    return Ok((found, true));
                }
                found.insert(path, entry.metadata().map_or(0, |data| data.len()));
            }
        }
    }
    Ok((found, false))
}

/// Whether two files of one size hold the same.
fn same(left: &Path, right: &Path, token: &CancellationToken) -> Result<bool> {
    let open = |path: &Path| {
        fs::File::open(path)
            .map(BufReader::new)
            .map_err(|e| failed("folders.unreadable", path, &e))
    };
    let (mut a, mut b) = (open(left)?, open(right)?);
    let (mut one, mut other) = (vec![0; 64 * 1024], vec![0; 64 * 1024]);
    loop {
        if token.is_cancelled() {
            return Err(cancelled());
        }
        let read = a
            .read(&mut one)
            .map_err(|e| failed("folders.unreadable", left, &e))?;
        if read == 0 {
            // Sizes were read before; one may have grown since.
            let more = b
                .read(&mut other[..1])
                .map_err(|e| failed("folders.unreadable", right, &e))?;
            return Ok(more == 0);
        }
        match b.read_exact(&mut other[..read]) {
            Ok(()) if one[..read] == other[..read] => {}
            Ok(()) => return Ok(false),
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
            Err(error) => return Err(failed("folders.unreadable", right, &error)),
        }
    }
}

impl FolderComparisons {
    pub fn new(documents: Arc<Documents>) -> Self {
        Self {
            documents,
            last: Mutex::new(HashMap::new()),
        }
    }

    pub fn compare(
        &self,
        window: &str,
        left: &Path,
        right: &Path,
        all: bool,
        token: &CancellationToken,
    ) -> Result<Comparison> {
        let folder = |path: &Path| {
            canonical(path)
                .ok()
                .filter(|path| path.is_dir())
                .ok_or_else(|| {
                    Error::new("folders.not-a-folder").with("path", path.display().to_string())
                })
        };
        let (left, right) = (folder(left)?, folder(right)?);
        if left == right {
            return Err(Error::new("folders.same").with("path", left.display().to_string()));
        }
        let ((ours, more), (theirs, more_there)) = std::thread::scope(|scope| {
            let other = scope.spawn(|| files_in(&right, all, token));
            let own = files_in(&left, all, token);
            let other = other
                .join()
                .unwrap_or_else(|_| Err(Error::new("folders.unreadable")));
            Ok::<_, Error>((own?, other?))
        })?;
        let mut told = Comparison {
            truncated: more || more_there,
            compared: ours.len(),
            ..Comparison::default()
        };
        let mut entries = BTreeMap::new();
        for (path, size) in &ours {
            let there = theirs.get(path).copied();
            // A file that cannot be read is told as different rather than failing the rest.
            let alike = there == Some(*size)
                && match same(&left.join(path), &right.join(path), token) {
                    Err(error) if error.code() == "folders.cancelled" => return Err(error),
                    answer => answer.unwrap_or(false),
                };
            if !alike {
                entries.insert(path.clone(), (Some(*size), there));
            }
        }
        for (path, size) in &theirs {
            if !ours.contains_key(path) {
                told.compared += 1;
                entries.insert(path.clone(), (None, Some(*size)));
            }
        }
        told.truncated |= entries.len() > MAX_ENTRIES;
        told.entries = entries
            .into_iter()
            .take(MAX_ENTRIES)
            .map(|(path, (left, right))| Entry { path, left, right })
            .collect();
        self.last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(window.to_string(), (left, right));
        Ok(told)
    }

    /// The folder on `side` of what `window` compared last, and the other one.
    fn folders(&self, window: &str, side: Side) -> Result<(PathBuf, PathBuf)> {
        let last = self
            .last
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (left, right) = last
            .get(window)
            .cloned()
            .ok_or_else(|| Error::new("folders.not-compared"))?;
        Ok(match side {
            Side::Left => (left, right),
            Side::Right => (right, left),
        })
    }

    /// The file `path` in `folder`; it cannot lead out of it, by `..` or by a link on the way.
    fn inside(folder: &Path, path: &str) -> Result<PathBuf> {
        let unknown = || Error::new("folders.unknown").with("path", path);
        let relative = Path::new(path);
        let plain = |part: Component| matches!(part, Component::Normal(_));
        if path.is_empty() || !relative.components().all(plain) {
            return Err(unknown());
        }
        let file = folder.join(relative);
        let there = file
            .ancestors()
            .find(|one| one.symlink_metadata().is_ok())
            .and_then(|one| canonical(one).ok());
        match there {
            Some(there) if there.starts_with(folder) => Ok(file),
            _ => Err(unknown()),
        }
    }

    /// Copies files to the folder on the side `to`, over those that are there. None is copied
    /// when the document of one that would be replaced has unsaved changes.
    pub fn copy(&self, window: &str, paths: &[String], to: Side) -> Result<()> {
        let (target, source) = self.folders(window, to)?;
        let mut copies = Vec::new();
        for path in paths {
            copies.push((Self::inside(&source, path)?, Self::inside(&target, path)?));
        }
        let unsaved: Vec<PathBuf> = self
            .documents
            .open_documents()
            .into_iter()
            .filter(|document| document.dirty)
            .filter_map(|document| canonical(Path::new(&document.path)).ok())
            .collect();
        for (from, onto) in &copies {
            // What is copied is what is on disk, so unsaved changes there would be missed too.
            if let Some(file) = [from, onto].into_iter().find(|file| unsaved.contains(file)) {
                return Err(Error::new("files.unsaved").with("path", file.display().to_string()));
            }
        }
        for (from, onto) in &copies {
            onto.parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| fs::copy(from, onto))
                .map_err(|e| failed("folders.not-copied", onto, &e))?;
        }
        Ok(())
    }

    /// The picture `path` on `side`: its media type and what it holds.
    pub fn picture(&self, window: &str, path: &str, side: Side) -> Result<(&'static str, Vec<u8>)> {
        let (folder, _) = self.folders(window, side)?;
        let file = Self::inside(&folder, path)?;
        let unknown = || Error::new("files.not-an-image").with("path", path);
        let media = picture_type(&file).ok_or_else(unknown)?;
        let size = fs::metadata(&file).map_or(u64::MAX, |data| data.len());
        if size > MAX_IMAGE_BYTES {
            return Err(unknown());
        }
        let bytes = fs::read(&file).map_err(|e| failed("folders.unreadable", &file, &e))?;
        Ok((media, bytes))
    }

    /// Adds the `folders/*` methods of the session of `window` to `router`.
    pub fn serve(self: &Arc<Self>, window: &str, router: &mut Router) -> Result<()> {
        #[derive(Deserialize)]
        struct CompareParams {
            left: PathBuf,
            right: PathBuf,
            #[serde(default)]
            all: bool,
        }
        #[derive(Deserialize)]
        struct CopyParams {
            paths: Vec<String>,
            to: Side,
        }
        #[derive(Deserialize)]
        struct PictureParams {
            path: String,
            side: Side,
        }
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("folders/compare", move |params, context| {
            let params: CompareParams = from_value(params)?;
            to_value(&this.compare(
                &label,
                &params.left,
                &params.right,
                params.all,
                &context.token,
            )?)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("folders/copy", move |params, _| {
            let params: CopyParams = from_value(params)?;
            this.copy(&label, &params.paths, params.to)?;
            Ok(Value::Null)
        })?;
        let (this, label) = (Arc::clone(self), window.to_string());
        router.request("folders/picture", move |params, _| {
            let params: PictureParams = from_value(params)?;
            let (media, bytes) = this.picture(&label, &params.path, params.side)?;
            Ok(json!({ "type": media, "data": BASE64.encode(bytes) }))
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "folder_compare_test.rs"]
mod tests;
