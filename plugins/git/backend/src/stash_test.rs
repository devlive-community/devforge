use super::*;

/// A repository with `a.txt`, `b.txt` and `old.txt` committed; `None` without git here.
fn repository() -> Option<(tempfile::TempDir, Git)> {
    let git = Git::located().ok()?;
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let run = |args: &[&str]| git.run(root, args, None).expect("git");
    run(&["init", "-q", "-b", "main"]);
    run(&["config", "user.name", "Ann"]);
    run(&["config", "user.email", "a@example.com"]);
    run(&["config", "commit.gpgsign", "false"]);
    run(&["config", "core.autocrlf", "false"]);
    for file in ["a.txt", "b.txt", "old.txt"] {
        std::fs::write(root.join(file), format!("{file}\n")).expect("write");
    }
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "first"]);
    Some((temp, git))
}

fn short(git: &Git, root: &Path) -> Vec<String> {
    let out = git.text(root, &["status", "--short"], None);
    out.expect("status").lines().map(str::to_string).collect()
}

fn hashes(git: &Git, root: &Path) -> Vec<String> {
    list(git, root).expect("list")["stashes"]
        .as_array()
        .expect("stashes")
        .iter()
        .filter_map(|stash| stash["hash"].as_str().map(str::to_string))
        .collect()
}

fn paths(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|path| path.to_string()).collect()
}

#[test]
fn only_the_chosen_files_are_put_aside() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    std::fs::write(root.join("a.txt"), "changed\n").expect("a");
    std::fs::write(root.join("b.txt"), "staged\n").expect("b");
    std::fs::write(root.join("new file.txt"), "new\n").expect("new");
    std::fs::write(root.join("loose.txt"), "loose\n").expect("loose");
    git.run(root, &["add", "b.txt"], None).expect("add");
    git.run(root, &["mv", "old.txt", "moved.txt"], None)
        .expect("mv");
    push(
        &git,
        root,
        " Half done: a ",
        &paths(&["a.txt", "new file.txt", "moved.txt"]),
    )
    .expect("stash");
    // The others stay, staged as they were.
    assert_eq!(short(&git, root), ["M  b.txt", "?? loose.txt"]);
    assert!(root.join("old.txt").is_file() && !root.join("moved.txt").exists());

    let listed = list(&git, root).expect("list");
    assert_eq!(listed["stashes"][0]["message"], "Half done: a");
    assert_eq!(listed["stashes"][0]["branch"], "main");
    let hash = hashes(&git, root).remove(0);
    let shown = details(&git, root, &hash).expect("details");
    assert_eq!(shown["message"], "Half done: a");
    let files: Vec<&str> = shown["files"]
        .as_array()
        .expect("files")
        .iter()
        .filter_map(|file| file["path"].as_str())
        .collect();
    assert_eq!(files, ["a.txt", "old.txt", "moved.txt", "new file.txt"]);
    let at = shown["files"][3]["at"].as_str().expect("at");
    let compared = history::compare_at(&git, root, at, "new file.txt", None).expect("compare");
    assert_eq!(compared, json!({ "before": "", "after": "new\n" }));

    let back = act(&git, root, &hash, Action::Pop).expect("pop");
    assert_eq!(back["conflicts"], false);
    assert!(hashes(&git, root).is_empty());
    let a = std::fs::read_to_string(root.join("a.txt")).expect("a");
    assert_eq!(a, "changed\n");
    assert!(root.join("new file.txt").is_file() && root.join("moved.txt").is_file());
}

#[test]
fn a_stash_that_conflicts_is_kept() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    std::fs::write(root.join("a.txt"), "aside\n").expect("a");
    push(&git, root, "", &paths(&["a.txt"])).expect("stash");
    assert_eq!(
        list(&git, root).expect("list")["stashes"][0]["message"],
        Value::Null
    );
    std::fs::write(root.join("a.txt"), "meanwhile\n").expect("a");
    let hash = hashes(&git, root).remove(0);
    // Git will not write over a change; nothing happens.
    assert_eq!(
        act(&git, root, &hash, Action::Pop)
            .expect_err("changed")
            .code(),
        "git.failed"
    );
    git.run(root, &["commit", "-q", "-am", "second"], None)
        .expect("commit");
    let popped = act(&git, root, &hash, Action::Pop).expect("pop");
    assert_eq!(popped["conflicts"], true);
    assert_eq!(hashes(&git, root), std::slice::from_ref(&hash));
    // Nothing is put aside before the conflict is resolved.
    std::fs::write(root.join("b.txt"), "b\n").expect("b");
    assert_eq!(
        push(&git, root, "", &paths(&["b.txt"]))
            .expect_err("conflict")
            .code(),
        "git.conflict"
    );
}

#[test]
fn a_stash_is_found_wherever_it_is_in_the_list() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    for file in ["a.txt", "b.txt"] {
        std::fs::write(root.join(file), "changed\n").expect("write");
        push(&git, root, file, &paths(&[file])).expect("stash");
    }
    let [newest, oldest] = &hashes(&git, root)[..] else {
        panic!("two stashes");
    };
    act(&git, root, newest, Action::Drop).expect("drop");
    act(&git, root, oldest, Action::Apply).expect("apply");
    assert_eq!(short(&git, root), [" M a.txt"]);
    assert_eq!(hashes(&git, root), std::slice::from_ref(oldest));
    assert_eq!(
        act(&git, root, newest, Action::Drop)
            .expect_err("gone")
            .code(),
        "git.stash-unknown"
    );
    assert_eq!(
        push(&git, root, "", &[]).expect_err("nothing").code(),
        "git.nothing-chosen"
    );
}
