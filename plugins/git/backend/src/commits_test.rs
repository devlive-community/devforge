use super::*;

/// A repository whose `main` has the commits `base`, `two` and `three`, each changing `f.txt`
/// or adding `g.txt`; `None` without git here.
pub(crate) fn repository() -> Option<(tempfile::TempDir, Git)> {
    let git = Git::located().ok()?;
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let run = |args: &[&str]| git.run(root, args, None).expect("git");
    run(&["init", "-q", "-b", "main"]);
    run(&["config", "user.name", "Ann"]);
    run(&["config", "user.email", "a@example.com"]);
    run(&["config", "commit.gpgsign", "false"]);
    run(&["config", "core.autocrlf", "false"]);
    for (message, file, text) in [
        ("base", "f.txt", "one\n"),
        ("two", "f.txt", "two\n"),
        ("three", "g.txt", "g\n"),
    ] {
        std::fs::write(root.join(file), text).expect("write");
        run(&["add", "-A"]);
        run(&["commit", "-q", "-m", message]);
    }
    Some((temp, git))
}

pub(crate) fn hash(git: &Git, root: &Path, revision: &str) -> String {
    let out = git.text(root, &["rev-parse", revision], None).expect("rev");
    out.trim().to_string()
}

fn subject(git: &Git, root: &Path) -> String {
    let out = git.text(root, &["log", "-1", "--format=%s"], None);
    out.expect("log").trim().to_string()
}

pub(crate) fn text(root: &Path, file: &str) -> String {
    std::fs::read_to_string(root.join(file)).expect("read")
}

#[test]
fn a_commit_is_undone_and_applied_again() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let three = hash(&git, root, "HEAD");
    assert_eq!(
        revert(&git, root, &three).expect("revert")["conflicts"],
        false
    );
    assert!(!root.join("g.txt").exists());
    assert_eq!(subject(&git, root), "Revert \"three\"");
    assert_eq!(
        cherry_pick(&git, root, &three).expect("pick")["conflicts"],
        false
    );
    assert_eq!(subject(&git, root), "three");
    // Again: there is nothing left to apply, and nothing stays under way.
    let before = hash(&git, root, "HEAD");
    assert_eq!(
        cherry_pick(&git, root, &three).expect_err("empty").code(),
        "git.no-effect"
    );
    assert_eq!(conflicts::operation(&git, root).expect("operation"), None);
    assert_eq!(hash(&git, root, "HEAD"), before);
}

#[test]
fn a_conflict_is_left_to_resolve() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let two = hash(&git, root, "HEAD~1");
    std::fs::write(root.join("f.txt"), "other\n").expect("write");
    git.run(root, &["commit", "-q", "-am", "four"], None)
        .expect("commit");
    assert_eq!(revert(&git, root, &two).expect("revert")["conflicts"], true);
    assert_eq!(
        conflicts::operation(&git, root).expect("operation"),
        Some(Operation::Revert)
    );
    // Nothing else starts meanwhile.
    for tried in [
        cherry_pick(&git, root, &two).map(|_| ()),
        reset(&git, root, &two, Reset::Hard),
    ] {
        assert_eq!(
            tried.expect_err("in progress").code(),
            "git.operation-in-progress"
        );
    }
}

#[test]
fn a_reset_keeps_or_drops_the_files() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let tip = hash(&git, root, "HEAD");
    let base = hash(&git, root, "HEAD~2");
    let staged = || {
        let out = git.text(root, &["diff", "--cached", "--name-only"], None);
        out.expect("diff").lines().count()
    };
    reset(&git, root, &base, Reset::Soft).expect("soft");
    assert_eq!((subject(&git, root).as_str(), staged()), ("base", 2));
    reset(&git, root, &tip, Reset::Soft).expect("back");
    reset(&git, root, &base, Reset::Mixed).expect("mixed");
    assert_eq!((text(root, "f.txt").as_str(), staged()), ("two\n", 0));
    reset(&git, root, &tip, Reset::Mixed).expect("back");
    reset(&git, root, &base, Reset::Hard).expect("hard");
    assert_eq!(text(root, "f.txt"), "one\n");
    assert!(!root.join("g.txt").exists());
}

#[test]
fn commits_already_pushed_are_counted() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let base = hash(&git, root, "HEAD~2");
    assert_eq!(
        leaving(&git, root, &base).expect("leaving"),
        json!({ "leaving": 2, "pushed": 0 })
    );
    git.run(
        root,
        &["update-ref", "refs/remotes/origin/main", "HEAD~1"],
        None,
    )
    .expect("ref");
    assert_eq!(
        leaving(&git, root, &base).expect("leaving"),
        json!({ "leaving": 2, "pushed": 1 })
    );
}

#[test]
fn only_plain_commits_are_taken() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let base = hash(&git, root, "HEAD~2");
    checkout(&git, root, &base).expect("checkout");
    assert_eq!(hash(&git, root, "HEAD"), base);
    for args in [
        &["switch", "-q", "-c", "side"][..],
        &["commit", "-q", "--allow-empty", "-m", "side"],
        &["merge", "-q", "--no-edit", "main"],
    ] {
        git.run(root, args, None).expect("git");
    }
    let merge = hash(&git, root, "HEAD");
    for tried in [revert(&git, root, &merge), cherry_pick(&git, root, &merge)] {
        assert_eq!(tried.expect_err("merge").code(), "git.merge-commit");
    }
    for odd in ["--all", "main", "0123456789"] {
        assert_eq!(
            reset(&git, root, odd, Reset::Hard)
                .expect_err("not a commit")
                .code(),
            "git.commit-unknown"
        );
    }
}
