//! The scripts of a project, kept as long as their files stay the same.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use devforge_process_sdk::roots::{MAX_FOLDERS, SKIPPED};
use devforge_sql_ide::{Catalog, Dialect, Script};

/// The endings of scripts.
const ENDINGS: &[&str] = &["sql", "ddl", "dml"];
/// The endings of files that may hold SQL among other things.
const HOSTS: &[&str] = &["java", "kt", "kts", "groovy", "xml"];
/// A larger script holds data rather than tables.
const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// The most scripts read.
const MAX_SCRIPTS: usize = 2000;
/// How long a list of a project's scripts is used before its folders are looked in again.
const LISTED: Duration = Duration::from_secs(5);

/// When a file was changed, and its length.
type Stamp = (SystemTime, u64);

#[derive(Debug, Default)]
struct Project {
    listed: Option<Instant>,
    paths: Vec<PathBuf>,
    scripts: HashMap<PathBuf, (Stamp, Arc<Script>)>,
    dialect: Option<Dialect>,
}

/// The scripts of the projects asked about.
#[derive(Debug, Default)]
pub struct Projects {
    known: Mutex<HashMap<PathBuf, Arc<Mutex<Project>>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

fn ends(path: &Path, endings: &[&str]) -> bool {
    path.extension()
        .is_some_and(|e| endings.iter().any(|ending| e.eq_ignore_ascii_case(ending)))
}

/// Whether the file at `path` is a script or may mention what scripts create.
pub fn may_hold_sql(path: &Path) -> bool {
    ends(path, ENDINGS) || ends(path, HOSTS)
}

/// The files in and below `root` that may mention a table or column outside scripts.
pub fn hosts(root: &Path) -> Vec<PathBuf> {
    list(root, HOSTS)
}

/// The text of the file at `path`; none when it is not text or too large to be written by hand.
pub fn read(path: &Path) -> Option<String> {
    let length = std::fs::metadata(path).ok()?.len();
    if length > MAX_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// The files with one of `endings` in and below `root`, sorted. Hidden folders and build output are not looked in,
/// and links are not followed.
fn list(root: &Path, endings: &[&str]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    let mut looked = 0;
    while let Some(folder) = pending.pop() {
        looked += 1;
        if looked > MAX_FOLDERS || found.len() >= MAX_SCRIPTS {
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
            } else if kind.is_file() && ends(Path::new(name.as_ref()), endings) {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    found.truncate(MAX_SCRIPTS);
    found
}

impl Project {
    fn scripts(&mut self, root: &Path, dialect: Option<Dialect>, now: Instant) -> Vec<Arc<Script>> {
        if self.dialect != dialect {
            self.dialect = dialect;
            self.scripts.clear();
        }
        if self
            .listed
            .is_none_or(|at| now.duration_since(at) >= LISTED)
        {
            self.paths = list(root, ENDINGS);
            self.listed = Some(now);
            let paths = &self.paths;
            self.scripts
                .retain(|path, _| paths.binary_search(path).is_ok());
        }
        let mut found = Vec::new();
        for path in &self.paths {
            let Ok(data) = std::fs::metadata(path) else {
                continue;
            };
            if data.len() > MAX_BYTES {
                continue;
            }
            let stamp = (
                data.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                data.len(),
            );
            if let Some((known, script)) = self.scripts.get(path)
                && *known == stamp
            {
                found.push(Arc::clone(script));
                continue;
            }
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let script = Arc::new(Script::read(path, &text, dialect));
            self.scripts
                .insert(path.clone(), (stamp, Arc::clone(&script)));
            found.push(script);
        }
        found
    }
}

impl Projects {
    /// The scripts of the project at `root`, if the file is in one, the script at `path` first
    /// and read from `text`, as the editor has it.
    pub fn catalog(
        &self,
        root: Option<&Path>,
        path: &Path,
        text: &str,
        dialect: Option<Dialect>,
    ) -> Catalog {
        let mut scripts = vec![Arc::new(Script::read(path, text, dialect))];
        if let Some(root) = root {
            let project = Arc::clone(lock(&self.known).entry(root.to_path_buf()).or_default());
            let others = lock(&project).scripts(root, dialect, Instant::now());
            scripts.extend(others.into_iter().filter(|s| s.path != path));
        }
        Catalog {
            scripts,
            home: None,
        }
    }
}

#[cfg(test)]
#[path = "project_test.rs"]
mod tests;
