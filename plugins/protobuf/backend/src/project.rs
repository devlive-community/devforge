//! The Protocol Buffers files of a project, and what one of them sees of the others.

use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use devforge_process_sdk::project_files::ProjectFiles;
pub use devforge_process_sdk::project_files::Texts;

use crate::parse::{File, Import, Item, Span, parse};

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

/// The files of the projects asked about.
#[derive(Debug, Clone)]
pub struct Projects(Arc<ProjectFiles<Proto>>);

impl Default for Projects {
    fn default() -> Self {
        let ends = |name: &str| name.to_ascii_lowercase().ends_with(".proto");
        Self(Arc::new(ProjectFiles::new(ends, Proto::new)))
    }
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
    pub fn files(&self) -> &ProjectFiles<Proto> {
        &self.0
    }

    /// The files of the project at `root`, the one at `path` first, read from `text` as the
    /// editor has it; `unsaved` is what editors have of others.
    pub fn world(&self, root: Option<&Path>, path: &Path, text: &str, unsaved: &Texts) -> World {
        World {
            files: self.0.all(root, path, text, unsaved),
            root: root.map(Path::to_path_buf),
            includes: includes(),
            projects: self.clone(),
        }
    }
}

/// The files a request is answered from; the one it is about is the first.
#[derive(Debug)]
pub struct World {
    pub files: Vec<Arc<Proto>>,
    root: Option<PathBuf>,
    includes: Vec<PathBuf>,
    projects: Projects,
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
        below.find_map(|path| self.projects.0.load(&path))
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
