use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{Priority, Progress, ProjectIndex, Stamp};
use crate::file_index::{Entries, Options};
use crate::indexes::{FileIndexer, IndexInput};

/// Indexes the words of `.txt` files and counts the files it read.
struct Words(Arc<AtomicUsize>, u32);

impl FileIndexer for Words {
    fn id(&self) -> &str {
        "words"
    }

    fn version(&self) -> u32 {
        self.1
    }

    fn accepts(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| e == "txt")
    }

    fn index(&self, input: &IndexInput<'_>) -> Entries {
        self.0.fetch_add(1, Ordering::SeqCst);
        String::from_utf8_lossy(input.content)
            .split_whitespace()
            .map(|w| (w.as_bytes().to_vec(), Vec::new()))
            .collect()
    }
}

/// The files of `root` as a sync takes them.
fn scan(root: &Path, open: &[&str]) -> Vec<(PathBuf, Stamp, Priority)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(root).expect("lists").flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let stamp = Stamp::of(&entry.metadata().expect("metadata"));
        let priority = if open.contains(&name.as_str()) {
            Priority::Open
        } else {
            Priority::Project
        };
        files.push((path, stamp, priority));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

fn open(store: &Path, reads: &Arc<AtomicUsize>, version: u32) -> ProjectIndex {
    ProjectIndex::open(
        store,
        "0.1.0",
        Options::default(),
        vec![Arc::new(Words(Arc::clone(reads), version))],
    )
    .expect("opens")
}

fn holders(project: &ProjectIndex, word: &str) -> Vec<String> {
    let mut names: Vec<String> = project
        .indexes()
        .get("words", word.as_bytes())
        .expect("reads")
        .into_iter()
        .filter_map(|(file, _)| project.path(file))
        .filter_map(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_project_is_indexed_once_and_only_changes_after() {
    let project_dir = tempfile::tempdir().expect("temp");
    let store = tempfile::tempdir().expect("temp");
    let root = project_dir.path();
    std::fs::write(root.join("a.txt"), "apple pear").expect("write");
    std::fs::write(root.join("b.txt"), "pear").expect("write");
    std::fs::write(root.join("c.bin"), [0u8, 1, 2]).expect("write");
    let reads = Arc::new(AtomicUsize::new(0));

    let mut project = open(store.path(), &reads, 1);
    assert!(project.is_dumb(), "nothing indexed yet");
    project.sync(scan(root, &[])).expect("syncs");
    assert_eq!(project.progress(), Progress { done: 0, total: 3 });
    assert_eq!(project.run(2).expect("runs"), 2);
    assert!(project.is_dumb());
    assert_eq!(project.run(10).expect("runs"), 1);
    assert!(!project.is_dumb());
    assert_eq!(project.progress(), Progress { done: 3, total: 3 });
    assert_eq!(holders(&project, "pear"), ["a.txt", "b.txt"]);
    assert_eq!(reads.load(Ordering::SeqCst), 2, "the .bin file is not read");
    project.flush().expect("flushes");
    drop(project);

    // Opened again: nothing changed, nothing to do.
    let mut project = open(store.path(), &reads, 1);
    assert!(project.is_dumb(), "until the files are compared");
    project.sync(scan(root, &[])).expect("syncs");
    assert!(!project.is_dumb());
    assert_eq!(holders(&project, "apple"), ["a.txt"]);

    // One file changes, one goes.
    std::fs::write(root.join("b.txt"), "plum and more").expect("write");
    std::fs::remove_file(root.join("a.txt")).expect("remove");
    project.sync(scan(root, &[])).expect("syncs");
    assert_eq!(project.progress().total, 1);
    project.run(10).expect("runs");
    assert!(holders(&project, "pear").is_empty());
    assert_eq!(holders(&project, "plum"), ["b.txt"]);
    assert_eq!(reads.load(Ordering::SeqCst), 3);
}

#[test]
fn open_files_go_first_and_a_new_index_version_reads_everything() {
    let project_dir = tempfile::tempdir().expect("temp");
    let store = tempfile::tempdir().expect("temp");
    let root = project_dir.path();
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(root.join(name), name).expect("write");
    }
    let reads = Arc::new(AtomicUsize::new(0));
    let mut project = open(store.path(), &reads, 1);
    project.sync(scan(root, &["c.txt"])).expect("syncs");
    project.run(1).expect("runs");
    assert_eq!(holders(&project, "c.txt"), ["c.txt"], "the open file first");
    // b.txt opens meanwhile: it moves ahead of a.txt.
    project
        .touch(&root.join("b.txt"), Priority::Open)
        .expect("touches");
    project.run(1).expect("runs");
    assert_eq!(holders(&project, "b.txt"), ["b.txt"]);
    assert!(holders(&project, "a.txt").is_empty());
    project.run(10).expect("runs");
    project.flush().expect("flushes");
    drop(project);

    let mut project = open(store.path(), &reads, 2);
    project.sync(scan(root, &[])).expect("syncs");
    assert_eq!(
        project.progress().total,
        3,
        "another version reads every file"
    );
    project.run(10).expect("runs");
    assert_eq!(holders(&project, "a.txt"), ["a.txt"]);
}

#[test]
fn unreadable_ids_start_the_project_over() {
    let store = tempfile::tempdir().expect("temp");
    let reads = Arc::new(AtomicUsize::new(0));
    drop(open(store.path(), &reads, 1));
    std::fs::write(store.path().join(super::PATHS), b"garbage").expect("write");
    let project = open(store.path(), &reads, 1);
    assert!(project.is_dumb());
    assert!(project.indexes().index("words").is_some());
}

#[test]
fn files_read_on_several_threads_all_land_in_the_index() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path().join("root");
    std::fs::create_dir(&root).expect("creates");
    let count = 500;
    for n in 0..count {
        std::fs::write(root.join(format!("f{n:03}.txt")), format!("common word{n}"))
            .expect("writes");
    }
    let reads = Arc::new(AtomicUsize::new(0));
    let mut index = open(&dir.path().join("store"), &reads, 1);
    index.sync(scan(&root, &[])).expect("syncs");
    let mut done = 0;
    loop {
        let did = index.run(37).expect("runs");
        if did == 0 {
            break;
        }
        done += did;
    }
    assert_eq!(done, count);
    assert_eq!(reads.load(Ordering::SeqCst), count);
    assert!(!index.is_dumb());
    let common = index.indexes().get("words", b"common").expect("reads");
    assert_eq!(common.len(), count);
    for n in [0, 199, 499] {
        let found = index
            .indexes()
            .get("words", format!("word{n}").as_bytes())
            .expect("reads");
        let path = index.path(found[0].0).expect("known");
        assert_eq!(path, root.join(format!("f{n:03}.txt")));
    }
}

#[test]
fn an_index_replaced_by_another_version_reads_every_file_again() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path().join("root");
    std::fs::create_dir(&root).expect("creates");
    std::fs::write(root.join("a.txt"), "alpha").expect("writes");
    std::fs::write(root.join("b.txt"), "beta").expect("writes");
    let reads = Arc::new(AtomicUsize::new(0));
    let mut index = open(&dir.path().join("store"), &reads, 1);
    index.sync(scan(&root, &[])).expect("syncs");
    while index.run(10).expect("runs") > 0 {}
    assert_eq!(reads.load(Ordering::SeqCst), 2);

    // The same version: nothing to do.
    index
        .replace(Arc::new(Words(Arc::clone(&reads), 1)))
        .expect("replaces");
    index.sync(scan(&root, &[])).expect("syncs");
    assert_eq!(index.run(10).expect("runs"), 0);

    let again = Arc::new(AtomicUsize::new(0));
    index
        .replace(Arc::new(Words(Arc::clone(&again), 2)))
        .expect("replaces");
    assert!(
        index
            .indexes()
            .get("words", b"alpha")
            .expect("reads")
            .is_empty()
    );
    index.sync(scan(&root, &[])).expect("syncs");
    while index.run(10).expect("runs") > 0 {}
    assert_eq!(again.load(Ordering::SeqCst), 2);
    assert_eq!(
        index.indexes().get("words", b"alpha").expect("reads").len(),
        1
    );
}

/// Indexes the words of `.txt` files under an id of its own, and counts the files it read.
struct Named(&'static str, Arc<AtomicUsize>, u32);

impl FileIndexer for Named {
    fn id(&self) -> &str {
        self.0
    }

    fn version(&self) -> u32 {
        self.2
    }

    fn accepts(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| e == "txt")
    }

    fn index(&self, input: &IndexInput<'_>) -> Entries {
        self.1.fetch_add(1, Ordering::SeqCst);
        Words(Arc::new(AtomicUsize::new(0)), 0).index(input)
    }
}

struct Two {
    _dir: tempfile::TempDir,
    root: PathBuf,
    store: PathBuf,
    first: Arc<AtomicUsize>,
    index: ProjectIndex,
}

fn two() -> Two {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path().join("root");
    std::fs::create_dir(&root).expect("creates");
    for name in ["a", "b", "c"] {
        std::fs::write(root.join(format!("{name}.txt")), name).expect("writes");
    }
    let store = dir.path().join("store");
    let first = Arc::new(AtomicUsize::new(0));
    let mut index = ProjectIndex::open(
        &store,
        "0.1.0",
        Options::default(),
        vec![
            Arc::new(Named("first", Arc::clone(&first), 1)),
            Arc::new(Named("second", Arc::new(AtomicUsize::new(0)), 1)),
        ],
    )
    .expect("opens");
    index.sync(scan(&root, &[])).expect("syncs");
    while index.run(10).expect("runs") > 0 {}
    index.flush().expect("flushes");
    assert_eq!(first.load(Ordering::SeqCst), 3);
    Two {
        _dir: dir,
        root,
        store,
        first,
        index,
    }
}

#[test]
fn an_index_that_starts_over_is_built_alone() {
    let mut two = two();
    let second = Arc::new(AtomicUsize::new(0));
    two.index
        .replace(Arc::new(Named("second", Arc::clone(&second), 2)))
        .expect("replaces");
    std::fs::write(two.root.join("b.txt"), "changed").expect("writes");
    two.index.sync(scan(&two.root, &[])).expect("syncs");
    assert!(two.index.is_dumb());
    while two.index.run(10).expect("runs") > 0 {}
    assert!(!two.index.is_dumb());
    assert_eq!(second.load(Ordering::SeqCst), 3);
    assert_eq!(
        two.first.load(Ordering::SeqCst),
        4,
        "the first index reads the changed file alone"
    );
    let holders = |id: &str, word: &[u8]| two.index.indexes().get(id, word).expect("reads").len();
    assert_eq!(holders("second", b"a"), 1);
    assert_eq!(holders("first", b"changed"), 1);
    assert_eq!(holders("second", b"changed"), 1);
}

#[test]
fn a_build_cut_short_goes_on_at_the_next_run() {
    let mut two = two();
    let second = Arc::new(AtomicUsize::new(0));
    two.index
        .replace(Arc::new(Named("second", Arc::clone(&second), 2)))
        .expect("replaces");
    two.index.sync(scan(&two.root, &[])).expect("syncs");
    assert_eq!(two.index.run(1).expect("runs"), 1);
    two.index.flush().expect("flushes");
    drop(two.index);

    let first = Arc::new(AtomicUsize::new(0));
    let again = Arc::new(AtomicUsize::new(0));
    let mut index = ProjectIndex::open(
        &two.store,
        "0.1.0",
        Options::default(),
        vec![
            Arc::new(Named("first", Arc::clone(&first), 1)),
            Arc::new(Named("second", Arc::clone(&again), 2)),
        ],
    )
    .expect("opens");
    index.sync(scan(&two.root, &[])).expect("syncs");
    while index.run(10).expect("runs") > 0 {}
    index.flush().expect("flushes");
    assert_eq!(
        first.load(Ordering::SeqCst),
        0,
        "the first index was complete"
    );
    assert_eq!(
        again.load(Ordering::SeqCst),
        2,
        "the file read before the cut comes from the content cache"
    );
    for word in [b"a", b"b", b"c"] {
        assert_eq!(index.indexes().get("second", word).expect("reads").len(), 1);
    }
    assert!(
        !two.store.join("building").exists(),
        "nothing left to build"
    );
}

#[test]
fn a_removed_index_takes_its_data_along() {
    let mut two = two();
    two.index.remove("second").expect("removes");
    assert!(!two.index.indexes().has("second"));
    assert!(!two.store.join("indexes").join("second").exists());
    two.index.sync(scan(&two.root, &[])).expect("syncs");
    assert_eq!(two.index.run(10).expect("runs"), 0);
}
