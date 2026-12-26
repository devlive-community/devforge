use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use devforge_index::{Entries, FileIndexer, IndexInput};

use super::{Indexing, State};
use crate::documents::Documents;
use crate::sessions::{Windows, lock};
use crate::tasks::Tasks;
use crate::testing::FakeShell;

/// Indexes the words of `.txt` files.
struct Words;

impl FileIndexer for Words {
    fn id(&self) -> &str {
        "words"
    }

    fn version(&self) -> u32 {
        1
    }

    fn accepts(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| e == "txt")
    }

    fn index(&self, input: &IndexInput<'_>) -> Entries {
        String::from_utf8_lossy(input.content)
            .split_whitespace()
            .map(|w| (w.as_bytes().to_vec(), Vec::new()))
            .collect()
    }
}

struct Setup {
    indexing: Arc<Indexing>,
    tasks: Arc<Tasks>,
    project: tempfile::TempDir,
    _store: tempfile::TempDir,
}

fn setup() -> Setup {
    let project = tempfile::tempdir().expect("temp");
    let store = tempfile::tempdir().expect("temp");
    std::fs::write(project.path().join("a.txt"), "apple pear").expect("write");
    std::fs::create_dir(project.path().join("src")).expect("dir");
    std::fs::write(project.path().join("src").join("b.txt"), "pear").expect("write");
    std::fs::create_dir(project.path().join(".git")).expect("dir");
    std::fs::write(project.path().join(".git").join("c.txt"), "pear").expect("write");
    let copy = project.path().join(".claude").join("worktrees").join("w");
    std::fs::create_dir_all(&copy).expect("dir");
    std::fs::write(copy.join("d.txt"), "pear").expect("write");
    std::fs::write(project.path().join(".notes.txt"), "pear").expect("write");
    let shell = Arc::new(FakeShell::default());
    lock(&shell.projects).insert("main".into(), project.path().to_path_buf());
    let tasks = Arc::new(Tasks::new());
    let indexing = Indexing::new(
        shell,
        Arc::clone(&tasks),
        Arc::new(Windows::default()),
        Arc::new(Documents::new().expect("documents")),
    );
    indexing.set_root(store.path().to_path_buf());
    indexing.add_indexer(Arc::new(Words));
    Setup {
        indexing,
        tasks,
        project,
        _store: store,
    }
}

/// Waits until the project of window `main` is ready.
fn ready(indexing: &Arc<Indexing>) -> super::Status {
    let started = Instant::now();
    loop {
        let status = indexing.status("main").expect("status").expect("a project");
        let idle = lock(&indexing.projects)
            .values()
            .all(|p| lock(&p.run).task.is_none());
        if status.state == State::Ready && idle {
            return status;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "{status:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn holders(indexing: &Indexing, root: &Path, word: &str) -> Vec<String> {
    let projects = lock(&indexing.projects);
    let index = lock(&projects[root].index);
    let mut names: Vec<String> = index
        .indexes()
        .get("words", word.as_bytes())
        .expect("reads")
        .into_iter()
        .filter_map(|(file, _)| index.path(file))
        .filter_map(|p| p.strip_prefix(root).ok())
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .collect();
    names.sort();
    names
}

#[test]
fn a_project_is_indexed_when_its_window_asks_and_again_when_it_changes() {
    let setup = setup();
    let root = setup.project.path();
    assert!(setup.indexing.is_dumb(root), "not started");
    let status = ready(&setup.indexing);
    assert_eq!(
        status.total, 3,
        "the files of hidden folders (.git, .claude) are left out, hidden files are not"
    );
    assert!(!setup.indexing.is_dumb(root));
    assert_eq!(
        holders(&setup.indexing, root, "pear"),
        [".notes.txt", "a.txt", "src/b.txt"]
    );

    std::fs::write(root.join("a.txt"), "plum").expect("write");
    setup.indexing.changed(root);
    ready(&setup.indexing);
    assert_eq!(
        holders(&setup.indexing, root, "pear"),
        [".notes.txt", "src/b.txt"]
    );
    assert_eq!(holders(&setup.indexing, root, "plum"), ["a.txt"]);
    let indexing_tasks = setup
        .tasks
        .list()
        .into_iter()
        .filter(|t| t.spec.title == "index.task")
        .count();
    assert_eq!(indexing_tasks, 1, "one indexing task in the list at a time");
}

#[test]
fn a_paused_project_waits_for_resume() {
    let setup = setup();
    let root = setup.project.path();
    ready(&setup.indexing);
    setup.indexing.pause("main").expect("pauses");
    std::fs::write(root.join("a.txt"), "plum").expect("write");
    setup.indexing.changed(root);
    let projects = lock(&setup.indexing.projects);
    let project = Arc::clone(&projects[root]);
    drop(projects);
    assert!(lock(&project.run).task.is_none(), "no task while paused");
    assert!(holders(&setup.indexing, root, "plum").is_empty());

    setup.indexing.resume("main").expect("resumes");
    ready(&setup.indexing);
    assert_eq!(holders(&setup.indexing, root, "plum"), ["a.txt"]);
}

#[test]
fn a_window_without_a_project_has_no_status() {
    let setup = setup();
    assert!(setup.indexing.status("other").expect("status").is_none());
    setup.indexing.pause("other").expect("nothing to pause");
}

/// The words index, version 2: the words of `.txt` files in capitals.
struct Shout;

impl FileIndexer for Shout {
    fn id(&self) -> &str {
        "words"
    }

    fn version(&self) -> u32 {
        2
    }

    fn accepts(&self, path: &Path) -> bool {
        Words.accepts(path)
    }

    fn index(&self, input: &IndexInput<'_>) -> Entries {
        String::from_utf8_lossy(input.content)
            .split_whitespace()
            .map(|w| (w.to_uppercase().into_bytes(), Vec::new()))
            .collect()
    }
}

#[test]
fn an_index_replaced_with_another_version_is_built_again_in_open_projects() {
    let setup = setup();
    let root = setup.project.path();
    ready(&setup.indexing);
    setup.indexing.replace_indexer(Arc::new(Words));
    ready(&setup.indexing);
    assert_eq!(
        holders(&setup.indexing, root, "pear").len(),
        3,
        "same version: kept"
    );

    setup.indexing.replace_indexer(Arc::new(Shout));
    ready(&setup.indexing);
    assert!(holders(&setup.indexing, root, "pear").is_empty());
    assert_eq!(
        holders(&setup.indexing, root, "PEAR"),
        [".notes.txt", "a.txt", "src/b.txt"]
    );
}
