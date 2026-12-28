use std::fs;
use std::path::Path;
use std::sync::Arc;

use devforge_base::CancellationToken;

use super::{FolderComparisons, Side};
use crate::documents::{Change, Documents};

const WINDOW: &str = "main";

fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let file = root.join(path);
        fs::create_dir_all(file.parent().expect("folder")).expect("folders");
        fs::write(file, text).expect("write");
    }
}

/// Two folders, `a` and `b`, and what compares them.
fn folders() -> (tempfile::TempDir, Arc<Documents>, FolderComparisons) {
    let home = tempfile::tempdir().expect("home");
    write(
        &home.path().join("a"),
        &[
            ("same.txt", "same"),
            ("sub/changed.txt", "one"),
            ("only.txt", "left"),
            ("node_modules/x.js", "x"),
            (".git/HEAD", "a"),
            ("turned", "a file here"),
        ],
    );
    write(
        &home.path().join("b"),
        &[
            ("same.txt", "same"),
            ("sub/changed.txt", "two"),
            ("new/there.txt", "right"),
            (".git/HEAD", "b"),
            ("turned/into.txt", "a folder there"),
        ],
    );
    let documents = Arc::new(Documents::new().expect("documents"));
    let folders = FolderComparisons::new(Arc::clone(&documents));
    (home, documents, folders)
}

fn told(folders: &FolderComparisons, home: &Path, all: bool) -> Vec<(String, bool, bool)> {
    let (a, b) = (home.join("a"), home.join("b"));
    let found = folders
        .compare(WINDOW, &a, &b, all, &CancellationToken::new())
        .expect("compared");
    assert!(!found.truncated);
    found
        .entries
        .into_iter()
        .map(|entry| (entry.path, entry.left.is_some(), entry.right.is_some()))
        .collect()
}

fn entry(path: &str, left: bool, right: bool) -> (String, bool, bool) {
    (path.to_string(), left, right)
}

#[test]
fn what_differs_is_told() {
    let (home, _, folders) = folders();
    let expected = [
        entry("new/there.txt", false, true),
        entry("only.txt", true, false),
        entry("sub/changed.txt", true, true),
        entry("turned", true, false),
        entry("turned/into.txt", false, true),
    ];
    assert_eq!(told(&folders, home.path(), false), expected);
    let all = told(&folders, home.path(), true);
    assert_eq!(all.len(), expected.len() + 1);
    assert!(all.contains(&entry("node_modules/x.js", true, false)));
}

#[test]
fn folders_that_cannot_be_compared_are_refused() {
    let (home, _, folders) = folders();
    let root = home.path();
    let compare = |left: &str, right: &str, token: &CancellationToken| {
        folders
            .compare(WINDOW, &root.join(left), &root.join(right), false, token)
            .expect_err("refused")
            .code()
            .to_string()
    };
    let token = CancellationToken::new();
    assert_eq!(compare("a", "a/../a", &token), "folders.same");
    assert_eq!(compare("a", "a/only.txt", &token), "folders.not-a-folder");
    assert_eq!(compare("a", "none", &token), "folders.not-a-folder");
    assert_eq!(
        folders
            .copy(WINDOW, &["only.txt".into()], Side::Right)
            .expect_err("nothing compared")
            .code(),
        "folders.not-compared"
    );
    token.cancel();
    assert_eq!(compare("a", "b", &token), "folders.cancelled");
}

#[test]
fn files_are_copied_to_either_side() {
    let (home, _, folders) = folders();
    let root = home.path();
    told(&folders, root, false);
    let copy = |path: &str, to| folders.copy(WINDOW, &[path.to_string()], to);
    copy("new/there.txt", Side::Left).expect("copied");
    copy("sub/changed.txt", Side::Right).expect("copied");
    copy("only.txt", Side::Right).expect("copied");
    let read = |path: &str| fs::read_to_string(root.join(path)).expect("read");
    assert_eq!(read("a/new/there.txt"), "right");
    assert_eq!(read("b/sub/changed.txt"), "one");
    assert_eq!(
        told(&folders, root, false),
        [
            entry("turned", true, false),
            entry("turned/into.txt", false, true)
        ]
    );
    // A folder is in the way.
    assert_eq!(
        copy("turned", Side::Right).expect_err("a folder").code(),
        "folders.not-copied"
    );
    for bad in ["../a/only.txt", "", "/etc/hosts", "sub/../only.txt"] {
        assert_eq!(
            copy(bad, Side::Right).expect_err("outside").code(),
            "folders.unknown",
            "{bad}"
        );
    }
}

#[cfg(unix)]
#[test]
fn links_are_not_followed() {
    let (home, _, folders) = folders();
    let root = home.path();
    write(&root.join("elsewhere"), &[("deep.txt", "x")]);
    write(&root.join("a"), &[("link/deep.txt", "mine")]);
    std::os::unix::fs::symlink(root.join("elsewhere"), root.join("b/link")).expect("link");
    assert!(told(&folders, root, false).contains(&entry("link/deep.txt", true, false)));
    let error = folders
        .copy(WINDOW, &["link/deep.txt".into()], Side::Right)
        .expect_err("leads out");
    assert_eq!(error.code(), "folders.unknown");
    let kept = fs::read_to_string(root.join("elsewhere/deep.txt")).expect("read");
    assert_eq!(kept, "x");
}

#[test]
fn unsaved_changes_are_not_written_over() {
    let (home, documents, folders) = folders();
    let root = home.path();
    told(&folders, root, false);
    let file = root.join("b/sub/changed.txt");
    let info = documents.open(WINDOW, &file).expect("open");
    let change = Change {
        from: 0,
        to: 0,
        insert: "typed ".into(),
    };
    documents
        .edit(WINDOW, info.id, info.version, &[change], None)
        .expect("edit");
    let error = folders
        .copy(
            WINDOW,
            &["only.txt".into(), "sub/changed.txt".into()],
            Side::Right,
        )
        .expect_err("unsaved");
    assert_eq!(error.code(), "files.unsaved");
    assert_eq!(fs::read_to_string(&file).expect("read"), "two");
    assert!(!root.join("b/only.txt").exists());
}
