//! Which files of a folder are the project's own: what search and the indexes look through.
//! Dependencies and build output can be many times the project, and hold copies of its classes.
//!
//! Left out are the metadata of version control, folders that only ever hold dependencies or
//! caches ([`ALWAYS`]), folders with a usual name of build output ([`OUTPUT`]) that Git ignores,
//! and other working trees of the same repository. Sources a build generates stay, as the
//! project's code uses them. Plugins declare more such folders with their languages
//! ([`declare`]); those named here hold for every project, as one without the plugin of its
//! language must not be slowed down by its dependencies. Links are not followed, so a link to a parent never loops.

use std::collections::BTreeSet;
use std::fs::{self, DirEntry};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, PoisonError, RwLock};

use devforge_ai::Ignore;
use devforge_vfs::VfsChangeSet;

use crate::project_watch::HIDDEN;

/// Folders of dependencies and caches, whatever Git says.
const ALWAYS: &[&str] = &[
    "node_modules",
    ".pnpm-store",
    ".gradle",
    ".venv",
    "__pycache__",
];
/// Folders of build output when Git ignores them: a source folder may have such a name too.
const OUTPUT: &[&str] = &[
    "target", "build", "dist", "out", "bin", "obj", "coverage", "venv", ".next", ".nuxt",
    ".output", ".turbo", ".cache",
];
/// Folders of generated sources in build output (Maven's and Gradle's).
const GENERATED: &[&str] = &["generated", "generated-sources", "generated-test-sources"];

/// Folders languages declare, besides those above.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folders {
    pub dependencies: BTreeSet<String>,
    pub output: BTreeSet<String>,
    pub generated: BTreeSet<String>,
}

impl Folders {
    pub fn extend(&mut self, other: &Self) {
        self.dependencies.extend(other.dependencies.iter().cloned());
        self.output.extend(other.output.iter().cloned());
        self.generated.extend(other.generated.iter().cloned());
    }

    fn is_dependencies(&self, name: &str) -> bool {
        ALWAYS.contains(&name) || self.dependencies.contains(name)
    }

    fn is_output(&self, name: &str) -> bool {
        OUTPUT.contains(&name) || self.output.contains(name)
    }

    fn is_generated(&self, name: &str) -> bool {
        GENERATED.contains(&name) || self.generated.contains(name)
    }
}

static DECLARED: LazyLock<RwLock<Arc<Folders>>> = LazyLock::new(RwLock::default);

/// The folders the languages of the enabled plugins declare are now `folders`.
pub fn declare(folders: Folders) {
    *DECLARED.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(folders);
}

fn declared() -> Arc<Folders> {
    Arc::clone(&DECLARED.read().unwrap_or_else(PoisonError::into_inner))
}

/// The rules of the `.gitignore` files from the root down to a folder, each with the depth of
/// its own folder.
type Rules = Vec<(usize, Arc<Ignore>)>;

fn rules_at(dir: &Path, depth: usize, above: &Rules) -> Rules {
    let mut rules = above.clone();
    if let Ok(text) = fs::read_to_string(dir.join(".gitignore")) {
        let mut own = Ignore::new([]);
        own.add(&text);
        rules.push((depth, Arc::new(own)));
    }
    rules
}

/// Whether the folder `segments` (from the root) is left out.
fn folder_left_out(segments: &[String], rules: &Rules, declared: &Folders) -> bool {
    let Some(name) = segments.last().map(String::as_str) else {
        return false;
    };
    if declared.is_dependencies(name) {
        return true;
    }
    declared.is_output(name)
        && rules.iter().any(|(depth, rules)| {
            // Rules for folders (`target/`) match what is in them.
            rules.ignores(&format!("{}/_", segments[*depth..].join("/")))
        })
}

/// Whether `dir` is another working tree of a repository, by its `.git` file.
fn is_worktree(git: &Path) -> bool {
    fs::read_to_string(git).is_ok_and(|text| text.replace('\\', "/").contains("/.git/worktrees/"))
}

/// Calls `visit` with each file of the project at `root` until it answers false. `enter` can
/// keep more folders out, by their name.
pub fn walk(
    root: &Path,
    enter: impl Fn(&str) -> bool,
    mut visit: impl FnMut(PathBuf, &DirEntry) -> bool,
) {
    let declared = declared();
    let mut pending = vec![(root.to_path_buf(), Vec::<String>::new(), Rules::new())];
    while let Some((dir, segments, above)) = pending.pop() {
        let Ok(listing) = fs::read_dir(&dir) else {
            continue;
        };
        let entries: Vec<DirEntry> = listing.flatten().collect();
        if !segments.is_empty()
            && entries.iter().any(|entry| {
                entry.file_name() == ".git"
                    && entry.file_type().is_ok_and(|kind| kind.is_file())
                    && is_worktree(&entry.path())
            })
        {
            continue;
        }
        let rules = rules_at(&dir, segments.len(), &above);
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            if HIDDEN.contains(&name.as_str()) {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if !kind.is_dir() {
                if !visit(path, &entry) {
                    return;
                }
                continue;
            }
            if !enter(&name) {
                continue;
            }
            let mut inside = segments.clone();
            inside.push(name);
            if !folder_left_out(&inside, &rules, &declared) {
                pending.push((path, inside, rules.clone()));
                continue;
            }
            let own = declared.generated.iter().map(String::as_str);
            let own = own.filter(|name| !GENERATED.contains(name));
            for generated in GENERATED.iter().copied().chain(own) {
                let path = path.join(generated);
                if path.is_dir() {
                    let mut inside = inside.clone();
                    inside.push(generated.to_string());
                    pending.push((path, inside, rules.clone()));
                }
            }
        }
    }
}

/// Whether `path` in the project at `root` is in a folder that is left out.
pub fn is_left_out(root: &Path, path: &Path) -> bool {
    let Ok(inside) = path.strip_prefix(root) else {
        return false;
    };
    let names: Vec<String> = inside
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    // Mostly none has such a name, and no rules need to be read.
    let declared = declared();
    let known = |name: &String| declared.is_dependencies(name) || declared.is_output(name);
    if !names.iter().any(known) {
        return false;
    }
    let (mut dir, mut rules) = (root.to_path_buf(), Rules::new());
    for (depth, name) in names.iter().enumerate() {
        rules = rules_at(&dir, depth, &rules);
        if folder_left_out(&names[..=depth], &rules, &declared) {
            return names
                .get(depth + 1)
                .is_none_or(|next| !declared.is_generated(next));
        }
        dir.push(name);
    }
    false
}

/// Whether `changes` touch the project's own files at `root`: a build writing its output does
/// not. With `listed`, only files that came or went count, or rules about what is left out.
pub fn touches(root: &Path, changes: &VfsChangeSet, listed: bool) -> bool {
    let own =
        |path: &devforge_vfs::VfsPath| path.to_local().is_none_or(|path| !is_left_out(root, &path));
    let rules = |path: &devforge_vfs::VfsPath| path.to_string().ends_with("/.gitignore");
    changes.created.iter().chain(&changes.deleted).any(own)
        || changes
            .modified
            .iter()
            .any(|path| (!listed || rules(path)) && own(path))
}

#[cfg(test)]
#[path = "own_files_test.rs"]
mod tests;
