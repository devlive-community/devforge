//! The Java files of a project.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use devforge_syntax::SyntaxNode;

/// The most files read.
const MOST_FILES: usize = 20_000;
/// Larger files are made by programs.
const LARGEST: u64 = 2 * 1024 * 1024;
/// Folders of what is made from the sources, and of dependencies.
const PASSED_OVER: [&str; 7] = [
    "target",
    "build",
    "out",
    "bin",
    "node_modules",
    "dist",
    "generated-sources",
];

/// The files open in the editor.
pub trait Texts {
    /// Those with their texts as they are in it.
    fn edited(&self) -> Vec<(PathBuf, String)>;
}

pub fn is_java(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending == "java")
}

/// The text of `path`, as it is in the editor when it is open.
pub fn text(texts: &dyn Texts, path: &Path) -> Option<String> {
    let edited = texts.edited().into_iter().find(|(open, _)| open == path);
    edited
        .map(|(_, text)| text)
        .or_else(|| std::fs::read_to_string(path).ok())
}

pub fn relative(project: &Path, path: &Path) -> String {
    let inner = path.strip_prefix(project).unwrap_or(path);
    inner.to_string_lossy().replace('\\', "/")
}

/// The Java files under `project`, in the order of their paths, and whether there are more.
fn all(project: &Path) -> (Vec<PathBuf>, bool) {
    let mut found = Vec::new();
    let mut left = vec![project.to_path_buf()];
    while let Some(folder) = left.pop() {
        let entries = std::fs::read_dir(&folder).into_iter().flatten();
        for entry in entries.filter_map(|entry| entry.ok()) {
            let name = entry.file_name().to_string_lossy().into_owned();
            // Links are not followed.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                // `src/main/java/com/shop/build` is a package.
                let made = PASSED_OVER.contains(&name.as_str())
                    && !path.components().any(|part| part.as_os_str() == "src");
                if !name.starts_with('.') && !made {
                    left.push(path);
                }
            } else if kind.is_file()
                && is_java(&path)
                && entry.metadata().is_ok_and(|data| data.len() <= LARGEST)
            {
                found.push(path);
            }
        }
    }
    found.sort_unstable();
    let limited = found.len() > MOST_FILES;
    found.truncate(MOST_FILES);
    (found, limited)
}

/// What was read of a project's files.
#[derive(Debug)]
pub struct Read<T> {
    pub found: Vec<(PathBuf, T)>,
    /// How many files there are.
    pub files: usize,
    /// Whether some were left out.
    pub limited: bool,
}

/// Asks `look` about the text and tree of every Java file of `project`, some at a time.
pub fn read<T: Send>(
    project: &Path,
    texts: &dyn Texts,
    look: &(dyn Fn(&str, &SyntaxNode) -> Option<T> + Sync),
) -> Read<T> {
    let (paths, limited) = all(project);
    let edited = texts.edited();
    let next = AtomicUsize::new(0);
    // One thread is left to the editor.
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get().saturating_sub(1))
        .clamp(1, 8);
    let work = || {
        let mut found = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(path) = paths.get(at) else {
                return found;
            };
            let open = edited.iter().find(|(open, _)| open == path);
            let text = match open {
                Some((_, text)) => Some(text.clone()),
                None => std::fs::read_to_string(path).ok(),
            };
            let Some(text) = text else { continue };
            let parsed = devforge_java_parser::parse(&text);
            if let Some(one) = look(&text, &parsed.syntax()) {
                found.push((at, one));
            }
        }
    };
    let mut found: Vec<(usize, T)> = std::thread::scope(|scope| {
        let running: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        running
            .into_iter()
            .flat_map(|thread| thread.join().unwrap_or_default())
            .collect()
    });
    found.sort_by_key(|(at, _)| *at);
    let files = paths.len();
    let found = found
        .into_iter()
        .map(|(at, one)| (paths[at].clone(), one))
        .collect();
    Read {
        found,
        files,
        limited,
    }
}
