use std::path::Path;

use serde_json::Value;

use super::*;

/// A repository with a commit of `a.txt` (ten lines) and `b.txt`; `None` without git here.
fn repository() -> Option<(tempfile::TempDir, Git)> {
    let git = Git::located().ok()?;
    let temp = tempfile::tempdir().expect("temp");
    let run = |args: &[&str]| git.run(temp.path(), args, None).expect("git");
    run(&["init", "-q", "-b", "main"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "commit.gpgsign", "false"]);
    run(&["config", "core.autocrlf", "false"]);
    write(temp.path(), "a.txt", numbers(&[]));
    write(temp.path(), "b.txt", "b\n");
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "first"]);
    Some((temp, git))
}

fn write(root: &Path, name: &str, text: impl AsRef<[u8]>) {
    std::fs::write(root.join(name), text).expect("write");
}

fn read(root: &Path, name: &str) -> String {
    std::fs::read_to_string(root.join(name)).expect("read")
}

/// The lines 1 to 10, some replaced.
fn numbers(changed: &[(usize, &str)]) -> String {
    (1..=10)
        .map(|n| {
            changed
                .iter()
                .find(|(line, _)| *line == n)
                .map_or_else(|| format!("{n}\n"), |(_, text)| format!("{text}\n"))
        })
        .collect()
}

fn all(view: &Value, key: &str) -> Vec<Value> {
    view["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| file[key].clone())
        .collect()
}

#[test]
fn changes_become_a_patch_that_brings_them_back() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    // A line that looks like a header once it is removed or added, and text that is not UTF-8.
    write(root, "a.txt", numbers(&[(2, "-- a/x"), (3, "++ b/x")]));
    write(root, "new file.txt", [0xD6, 0xD0, b'\n']);
    write(root, "pic.bin", [0u8, 1, 2, 255]);
    std::fs::remove_file(root.join("b.txt")).expect("remove");
    let names = ["a.txt", "b.txt", "new file.txt", "pic.bin"].map(String::from);
    let scratch = tempfile::tempdir().expect("scratch");
    let staged = git.text(root, &["diff", "--cached"], None).expect("diff");
    let patch = of_changes(&git, root, &names, scratch.path()).expect("patch");
    assert_eq!(
        git.text(root, &["diff", "--cached"], None).expect("diff"),
        staged,
        "nothing is staged"
    );
    assert_eq!(
        give(patch.clone(), None).expect_err("not text").code(),
        "git.patch-not-text"
    );
    let file = scratch.path().join("x.patch");
    give(patch, Some(&file)).expect("write");
    let source = Source::File(file);

    let there = view(&git, root, &source).expect("view");
    assert_eq!(all(&there, "fits"), ["done"; 4], "{there}");

    git.run(root, &["reset", "-q", "--hard"], None)
        .expect("reset");
    std::fs::remove_file(root.join("new file.txt")).expect("remove");
    std::fs::remove_file(root.join("pic.bin")).expect("remove");
    let shown = view(&git, root, &source).expect("view");
    assert_eq!(
        all(&shown, "path"),
        ["a.txt", "b.txt", "new file.txt", "pic.bin"]
    );
    assert_eq!(
        all(&shown, "state"),
        ["modified", "deleted", "added", "added"]
    );
    assert_eq!(all(&shown, "fits"), ["yes"; 4]);
    assert_eq!(shown["files"][0]["added"], 2);
    assert_eq!(shown["files"][3]["binary"], true);

    let done = apply(&git, root, &source, &[0, 2, 3], false).expect("apply");
    assert_eq!(done["conflicts"], false);
    assert_eq!(
        read(root, "a.txt"),
        numbers(&[(2, "-- a/x"), (3, "++ b/x")])
    );
    assert_eq!(read(root, "b.txt"), "b\n", "not chosen");
    assert_eq!(
        std::fs::read(root.join("new file.txt")).expect("read"),
        [0xD6, 0xD0, b'\n']
    );
    assert_eq!(
        std::fs::read(root.join("pic.bin")).expect("read"),
        [0, 1, 2, 255]
    );
}

#[test]
fn a_commit_that_no_longer_fits_is_merged_leaving_conflicts() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let run = |args: &[&str]| git.text(root, args, None).expect("git");
    write(root, "a.txt", numbers(&[(5, "five")]));
    write(root, "b.txt", "bee\n");
    run(&["commit", "-q", "-am", "Say it\n\ndiff of a sort"]);
    let hash = run(&["rev-parse", "HEAD"]).trim().to_string();
    let patch = of_commit(&git, root, &hash).expect("patch");
    let text = String::from_utf8(patch).expect("text");
    assert!(text.contains("Subject: [PATCH] Say it"), "{text}");
    run(&["reset", "-q", "--hard", "HEAD~1"]);
    write(root, "a.txt", numbers(&[(5, "cinq")]));
    run(&["commit", "-q", "-am", "Say it otherwise"]);

    let source = Source::Text(text.trim_end().to_string());
    let shown = view(&git, root, &source).expect("view");
    assert_eq!(all(&shown, "fits"), ["no", "yes"], "{shown}");
    assert!(shown["files"][0]["reason"].is_string());
    apply(&git, root, &source, &[0, 1], false).expect_err("does not fit");
    assert_eq!(read(root, "b.txt"), "b\n", "all or nothing");
    let done = apply(&git, root, &source, &[0, 1], true).expect("merge");
    assert_eq!(done["conflicts"], true);
    assert!(read(root, "a.txt").contains("<<<<<<<"));
    assert_eq!(read(root, "b.txt"), "bee\n");
}

#[test]
fn the_first_commit_and_a_merge_have_patches_too() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let run = |args: &[&str]| git.text(root, args, None).expect("git");
    let first = run(&["rev-parse", "HEAD"]).trim().to_string();
    let patch = of_commit(&git, root, &first).expect("patch");
    assert_eq!(parts(&patch, 1).len(), 2);
    run(&["checkout", "-q", "-b", "side"]);
    write(root, "b.txt", "side\n");
    run(&["commit", "-q", "-am", "side"]);
    run(&["checkout", "-q", "main"]);
    run(&["merge", "-q", "--no-ff", "-m", "merge", "side"]);
    let merge = run(&["rev-parse", "HEAD"]).trim().to_string();
    let patch = of_commit(&git, root, &merge).expect("patch");
    let found = parts(&patch, 1);
    assert_eq!(found.iter().map(Part::path).collect::<Vec<_>>(), ["b.txt"]);
}

#[test]
fn patches_of_other_tools_are_read() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    // Names without a/ and b/, with times, and Windows line ends in the headers.
    let text = "Index: b.txt\n====\n--- b.txt\t2026-01-01 10:00\n+++ b.txt\t2026-01-02 10:00\n@@ -1 +1,2 @@\n b\n+c\n";
    let source = Source::Text(text.into());
    let shown = view(&git, root, &source).expect("view");
    assert_eq!(all(&shown, "path"), ["b.txt"]);
    assert_eq!(all(&shown, "fits"), ["yes"], "{shown}");
    apply(&git, root, &source, &[0], false).expect("apply");
    assert_eq!(read(root, "b.txt"), "b\nc\n");

    for not_one in ["", "hello\nworld\n", "--- a rule\ntext\n"] {
        let error = view(&git, root, &Source::Text(not_one.into())).expect_err("no patch");
        assert_eq!(error.code(), "git.patch-invalid");
    }
}

#[test]
fn a_renamed_file_keeps_both_names() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    git.run(root, &["mv", "a.txt", "c d.txt"], None)
        .expect("mv");
    write(root, "c d.txt", numbers(&[(1, "one")]));
    let scratch = tempfile::tempdir().expect("scratch");
    let patch = of_changes(&git, root, &["c d.txt".into()], scratch.path()).expect("patch");
    let found = parts(&patch, 1);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].state(), found[0].path()), ("renamed", "c d.txt"));
    assert_eq!(found[0].before.as_deref(), Some("a.txt"));
}
