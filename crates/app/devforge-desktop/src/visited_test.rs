use std::fs;
use std::path::Path;
use std::sync::Arc;

use devforge_store::Store;

use super::{Bookmark, LIMIT, Visited};
use crate::projects::Shell;
use crate::sessions::Windows;
use crate::testing::FakeShell;

fn visited() -> Visited {
    Visited::new(
        Arc::new(Store::in_memory().expect("store")),
        Arc::new(FakeShell::default()) as Arc<dyn Shell>,
        Arc::new(Windows::default()),
    )
    .expect("visited")
}

fn file(root: &Path, name: &str) -> String {
    let path = root.join(name);
    fs::create_dir_all(path.parent().expect("folder")).expect("folder");
    fs::write(&path, "").expect("file");
    path.display().to_string()
}

#[test]
fn files_shown_last_come_first_and_know_when_they_were_edited() {
    let dir = tempfile::tempdir().expect("dir");
    let (visited, root) = (visited(), dir.path());
    let (a, b) = (file(root, "src/a.txt"), file(root, "b.txt"));
    visited.note(root, &a, true, 1).expect("a");
    visited.note(root, &b, false, 2).expect("b");
    visited.note(root, &a, false, 3).expect("a again");
    let gone = root.join("gone.txt").display().to_string();
    visited.note(root, &gone, false, 4).expect("gone");

    let found = visited.recent_files(root).expect("files");
    let seen: Vec<_> = found
        .iter()
        .map(|f| (f.name.as_str(), f.folder.as_str(), f.edited_at))
        .collect();
    assert_eq!(seen, [("a.txt", "src", Some(1)), ("b.txt", "", None)]);
    assert!(
        visited
            .recent_files(Path::new("/elsewhere"))
            .expect("other project")
            .is_empty()
    );
}

#[test]
fn only_the_latest_files_are_remembered() {
    let dir = tempfile::tempdir().expect("dir");
    let (visited, root) = (visited(), dir.path());
    for i in 0..LIMIT + 3 {
        let path = file(root, &format!("{i}.txt"));
        visited
            .note(root, &path, false, i64::try_from(i).expect("time"))
            .expect("note");
    }
    let found = visited.recent_files(root).expect("files");
    assert_eq!(found.len(), LIMIT);
    assert_eq!(found[0].name, format!("{}.txt", LIMIT + 2));
}

#[test]
fn bookmarks_are_kept_by_file_and_line() {
    let dir = tempfile::tempdir().expect("dir");
    let (visited, root) = (visited(), dir.path());
    let path = file(root, "a.txt");
    let mark = |line, text: &str| Bookmark {
        line,
        text: text.into(),
    };
    visited
        .set_bookmarks(
            root,
            &path,
            &[mark(9, "  nine "), mark(2, "two"), mark(9, "again")],
        )
        .expect("set");
    let files = visited.bookmarks(root).expect("bookmarks");
    assert_eq!(files.len(), 1);
    assert!(files[0].exists);
    assert_eq!(files[0].items, [mark(2, "two"), mark(9, "nine")]);

    visited.set_bookmarks(root, &path, &[]).expect("clear");
    assert!(visited.bookmarks(root).expect("bookmarks").is_empty());
}
