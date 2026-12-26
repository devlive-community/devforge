//! The Protocol Buffers files of a project, and what one of them sees of the others.

use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use devforge_process_sdk::roots::{MAX_FOLDERS, SKIPPED};

use crate::parse::{File, Import, Item, Span, parse};

const ENDING: &str = "proto";
/// A larger file is generated.
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_FILES: usize = 5000;
/// How long a list of a project's files is used before its folders are looked in again.
const LISTED: Duration = Duration::from_secs(5);
/// How many imports of imports are followed.
const MAX_DEPTH: usize = 32;

/// A file as it was read.
#[derive(Debug)]
pub struct Proto {
    pub path: PathBuf,
    pub text: String,
    pub file: File,
}

impl Proto {
    pub fn new(path: &Path, text: &str) -> Self {
        Self {
            path: path.to_path_buf(),
            text: text.to_string(),
            file: parse(text),
        }
    }
}

/// When a file was changed, and its length.
type Stamp = (SystemTime, u64);
type Known = HashMap<PathBuf, (Stamp, Arc<Proto>)>;
/// Texts of files by path.
pub type Texts = HashMap<PathBuf, String>;

#[derive(Debug, Default)]
struct Project {
    listed: Option<Instant>,
    paths: Vec<PathBuf>,
}

/// The files of the projects asked about.
#[derive(Debug, Default)]
pub struct Projects {
    known: Mutex<HashMap<PathBuf, Project>>,
    read: Arc<Mutex<Known>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// Whether the file at `path` is one of ours.
pub fn is_proto(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ENDING))
}

/// The files in and below `root`, sorted. Hidden folders and build output are not looked in,
/// and links are not followed.
fn list(root: &Path) -> Vec<PathBuf> {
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
            } else if kind.is_file() && is_proto(Path::new(name.as_ref())) {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    found.truncate(MAX_FILES);
    found
}

/// The file at `path`, read again only when it changed.
fn load(known: &Mutex<Known>, path: &Path) -> Option<Arc<Proto>> {
    let data = std::fs::metadata(path).ok()?;
    if data.len() > MAX_BYTES || !data.is_file() {
        return None;
    }
    let changed = data.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let stamp = (changed, data.len());
    if let Some((then, proto)) = lock(known).get(path)
        && *then == stamp
    {
        return Some(Arc::clone(proto));
    }
    let bytes = std::fs::read(path).ok()?;
    let proto = Arc::new(Proto::new(path, &String::from_utf8_lossy(&bytes)));
    lock(known).insert(path.to_path_buf(), (stamp, Arc::clone(&proto)));
    Some(proto)
}

/// Where the compiler keeps the files of `google/protobuf`: beside its own folder.
fn includes() -> Vec<PathBuf> {
    let path = devforge_base::programs::search_path()
        .map(std::ffi::OsStr::to_os_string)
        .or_else(|| std::env::var_os("PATH"));
    let name = if cfg!(windows) {
        "protoc.exe"
    } else {
        "protoc"
    };
    let folders = path.iter().flat_map(std::env::split_paths);
    folders
        .filter(|folder| folder.join(name).is_file())
        .filter_map(|folder| Some(folder.parent()?.join("include")))
        .filter(|folder| folder.is_dir())
        .collect()
}

impl Projects {
    /// The files of the project at `root`, the one at `path` first, read from `text` as the
    /// editor has it; `unsaved` is what editors have of others.
    pub fn world(&self, root: Option<&Path>, path: &Path, text: &str, unsaved: &Texts) -> World {
        let mut files = vec![Arc::new(Proto::new(path, text))];
        if let Some(root) = root {
            let paths = {
                let mut known = lock(&self.known);
                let project = known.entry(root.to_path_buf()).or_default();
                if project.listed.is_none_or(|at| at.elapsed() >= LISTED) {
                    project.paths = list(root);
                    project.listed = Some(Instant::now());
                }
                project.paths.clone()
            };
            let others = paths.iter().filter(|other| *other != path);
            files.extend(others.filter_map(|other| match unsaved.get(other) {
                Some(text) => Some(Arc::new(Proto::new(other, text))),
                None => load(&self.read, other),
            }));
        }
        World {
            files,
            root: root.map(Path::to_path_buf),
            includes: includes(),
            read: Arc::clone(&self.read),
        }
    }
}

/// The files a request is answered from; the one it is about is the first.
#[derive(Debug)]
pub struct World {
    pub files: Vec<Arc<Proto>>,
    root: Option<PathBuf>,
    includes: Vec<PathBuf>,
    read: Arc<Mutex<Known>>,
}

/// What a file sees: itself, what it imports, and what those import publicly.
#[derive(Debug)]
pub struct Visible {
    pub files: Vec<Arc<Proto>>,
    /// Whether every import was found: only then is a name nothing declares a mistake.
    pub complete: bool,
}

/// An item and the file that declares it.
#[derive(Debug, Clone)]
pub struct Found {
    pub proto: Arc<Proto>,
    pub index: usize,
}

impl Found {
    pub fn item(&self) -> &Item {
        &self.proto.file.items[self.index]
    }
}

fn shared(a: &Path, b: &Path) -> usize {
    let pairs = a.components().zip(b.components());
    pairs.take_while(|(a, b)| a == b).count()
}

impl World {
    pub fn current(&self) -> &Arc<Proto> {
        &self.files[0]
    }

    /// The file `import` of the one at `from` names: the nearest whose path ends so.
    pub fn imported(&self, from: &Path, import: &Import) -> Option<Arc<Proto>> {
        let wanted = Path::new(&import.path);
        let plain = |part: Component<'_>| matches!(part, Component::Normal(_));
        if import.path.is_empty() || !wanted.components().all(plain) {
            return None;
        }
        let ends = |file: &&Arc<Proto>| file.path.ends_with(wanted);
        let near = self.files.iter().filter(ends);
        if let Some(found) = near.max_by_key(|file| shared(&file.path, from)) {
            return Some(Arc::clone(found));
        }
        let mut below = self.includes.iter().map(|folder| folder.join(wanted));
        below.find_map(|path| load(&self.read, &path))
    }

    pub fn visible(&self, proto: &Arc<Proto>) -> Visible {
        let mut seen = Visible {
            files: vec![Arc::clone(proto)],
            complete: true,
        };
        let mut pending = vec![(Arc::clone(proto), 0)];
        while let Some((from, depth)) = pending.pop() {
            for import in &from.file.imports {
                if depth > 0 && !import.public || depth > MAX_DEPTH {
                    continue;
                }
                match self.imported(&from.path, import) {
                    None => seen.complete = false,
                    Some(found) if seen.files.iter().any(|f| f.path == found.path) => {}
                    Some(found) => {
                        seen.files.push(Arc::clone(&found));
                        pending.push((found, depth + 1));
                    }
                }
            }
        }
        seen
    }

    /// How the project's files would import the one at `path`.
    pub fn import_path(&self, path: &Path) -> String {
        let mut roots: BTreeSet<PathBuf> = BTreeSet::new();
        // The folders imports are looked for in already.
        for proto in &self.files {
            for import in &proto.file.imports {
                if let Some(found) = self.imported(&proto.path, import) {
                    let depth = Path::new(&import.path).components().count();
                    roots.extend(found.path.ancestors().nth(depth).map(Path::to_path_buf));
                }
            }
        }
        let holds = |root: &&PathBuf| path.starts_with(root);
        let learned = roots
            .iter()
            .filter(holds)
            .max_by_key(|r| r.components().count());
        let folder = path.parent().unwrap_or(path);
        // A package's folder says where its files are looked for: `shop/v1` for `shop.v1`.
        let package = self.files.iter().find(|file| file.path == path);
        let package = package.map(|file| file.file.package.replace('.', "/"));
        let of_package = package
            .filter(|p| !p.is_empty() && folder.ends_with(p))
            .and_then(|p| folder.ancestors().nth(Path::new(&p).components().count()));
        let named = folder.ancestors().find(|folder| {
            let inside = self
                .root
                .as_ref()
                .is_some_and(|root| folder.starts_with(root));
            inside && (folder.ends_with("proto") || folder.ends_with("protos"))
        });
        let root = learned
            .map(PathBuf::as_path)
            .or(of_package)
            .or(named)
            .or(self.root.as_deref())
            .unwrap_or(folder);
        let inner = path.strip_prefix(root).unwrap_or(path);
        let parts = inner.components();
        let parts: Vec<_> = parts.map(|c| c.as_os_str().to_string_lossy()).collect();
        parts.join("/")
    }
}

/// The names `files` declare, for looking up what a name in one of them stands for.
#[derive(Debug, Default)]
pub struct Names {
    known: HashMap<String, Found>,
}

impl Names {
    pub fn new(files: &[Arc<Proto>]) -> Self {
        let mut known = HashMap::new();
        for proto in files {
            for (index, item) in proto.file.items.iter().enumerate() {
                let found = || Found {
                    proto: Arc::clone(proto),
                    index,
                };
                known.entry(item.full.clone()).or_insert_with(found);
            }
        }
        Self { known }
    }

    pub fn get(&self, full: &str) -> Option<&Found> {
        self.known.get(full)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Found> {
        self.known.values()
    }

    /// What `name` stands for in `scope`: looked for there first, then outward.
    pub fn resolve(&self, scope: &str, name: &str, fits: fn(&Item) -> bool) -> Option<&Found> {
        let fitting = |full: &str| self.get(full).filter(|found| fits(found.item()));
        if let Some(absolute) = name.strip_prefix('.') {
            return fitting(absolute);
        }
        let mut scope = scope;
        while !scope.is_empty() {
            if let Some(found) = fitting(&format!("{scope}.{name}")) {
                return Some(found);
            }
            scope = scope.rsplit_once('.').map_or("", |(outer, _)| outer);
        }
        fitting(name)
    }
}

/// The parts of a written name, each with the whole name it stands for; `full` is what the last
/// one does.
pub fn parts(text: &str, written: Span, full: &str) -> Vec<(Span, String)> {
    let mut found = Vec::new();
    let mut full = full;
    let mut end = written.end;
    loop {
        let before = &text[written.start..end];
        let start = before
            .rfind('.')
            .map_or(written.start, |dot| written.start + dot + 1);
        let part = &text[start..end];
        let blank = part.len() - part.trim_start().len();
        let start = start + blank;
        let span = Span {
            start,
            end: start + text[start..end].trim_end().len(),
        };
        if span.start < span.end {
            found.push((span, full.to_string()));
        }
        let dot = before.rfind('.');
        match (dot, full.rsplit_once('.')) {
            (Some(dot), Some((outer, _))) => {
                end = written.start + dot;
                full = outer;
            }
            _ => return found,
        }
    }
}

#[cfg(test)]
#[path = "project_test.rs"]
mod tests;
