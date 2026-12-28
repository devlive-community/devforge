use std::path::Path;

use super::*;

/// A repository with one commit of `a.txt` and `b.txt`; `None` without git here.
fn repository() -> Option<(tempfile::TempDir, Git)> {
    let git = Git::located().ok()?;
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let run = |args: &[&str]| git.run(root, args, None).expect("git");
    run(&["init", "-q", "-b", "main"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "commit.gpgsign", "false"]);
    std::fs::write(root.join("a.txt"), "one\n").expect("a");
    std::fs::write(root.join("b.txt"), "two\n").expect("b");
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "first"]);
    Some((temp, git))
}

fn paths(git: &Git, root: &Path) -> Vec<(String, State)> {
    status(git, root)
        .expect("status")
        .changes
        .iter()
        .map(|c| (c.path.clone(), c.state()))
        .collect()
}

#[test]
fn a_change_is_compared_with_the_last_commit() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    std::fs::write(root.join("a.txt"), "one\nmore\n").expect("a");
    std::fs::write(root.join("new.txt"), "fresh\n").expect("new");
    let compared = compare(&git, root, "a.txt").expect("compare");
    assert_eq!(compared["before"], "one\n");
    assert_eq!(compared["after"], "one\nmore\n");
    let fresh = compare(&git, root, "new.txt").expect("compare");
    assert_eq!(fresh["before"], "");
    assert_eq!(fresh["state"], "unversioned");
    std::fs::write(root.join("bin.dat"), [0u8, 1, 2]).expect("bin");
    assert_eq!(
        compare(&git, root, "bin.dat").expect_err("binary").code(),
        "git.binary"
    );
    assert_eq!(
        compare(&git, root, "b.txt").expect_err("unchanged").code(),
        "git.change-unknown"
    );
}

#[test]
fn only_the_chosen_files_are_committed() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    std::fs::write(root.join("a.txt"), "changed\n").expect("a");
    std::fs::write(root.join("b.txt"), "changed\n").expect("b");
    std::fs::write(root.join("c d.txt"), "new\n").expect("c");
    // b.txt is staged but not chosen: it stays staged and out of the commit.
    git.run(root, &["add", "b.txt"], None).expect("add");
    let scratch = temp.path().join(".git/devforge-scratch");
    let args = CommitArgs {
        message: "Change a\n\n#12 stays".into(),
        paths: vec!["a.txt".into(), "c d.txt".into()],
        amend: false,
        issue: None,
    };
    let done = commit(&git, root, &args, &scratch).expect("commit");
    assert_eq!(done["summary"], "Change a");
    assert_eq!(
        paths(&git, root),
        vec![("b.txt".to_string(), State::Modified)]
    );
    let status = status(&git, root).expect("status");
    assert_eq!(status.changes[0].index, 'M');
    assert_eq!(
        last_message(&git, root).expect("message"),
        "Change a\n\n#12 stays"
    );
    let amended = CommitArgs {
        message: "Change a and c".into(),
        paths: vec![],
        amend: true,
        issue: None,
    };
    commit(&git, root, &amended, &scratch).expect("amend");
    let count = git
        .text(root, &["rev-list", "--count", "HEAD"], None)
        .expect("count");
    assert_eq!(count.trim(), "2");
    assert_eq!(last_message(&git, root).expect("message"), "Change a and c");
}

#[test]
fn a_commit_needs_a_message_and_files() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let scratch = temp.path().join(".git/devforge-scratch");
    let mut args = CommitArgs {
        message: " ".into(),
        paths: vec!["a.txt".into()],
        amend: false,
        issue: None,
    };
    assert_eq!(
        commit(&git, root, &args, &scratch)
            .expect_err("no message")
            .code(),
        "git.no-message"
    );
    args.message = "x".into();
    args.paths.clear();
    assert_eq!(
        commit(&git, root, &args, &scratch)
            .expect_err("nothing")
            .code(),
        "git.nothing-chosen"
    );
}

#[test]
fn deletions_and_renames_are_committed_whole() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    git.run(root, &["mv", "a.txt", "renamed.txt"], None)
        .expect("mv");
    std::fs::remove_file(root.join("b.txt")).expect("rm");
    let changes = paths(&git, root);
    assert!(changes.contains(&("renamed.txt".to_string(), State::Renamed)));
    let args = CommitArgs {
        message: "Move".into(),
        paths: vec!["renamed.txt".into(), "b.txt".into()],
        amend: false,
        issue: None,
    };
    commit(&git, root, &args, &temp.path().join(".git/s")).expect("commit");
    assert!(paths(&git, root).is_empty());
}

#[test]
fn rollback_returns_files_to_the_last_commit() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    std::fs::write(root.join("a.txt"), "changed\n").expect("a");
    std::fs::remove_file(root.join("b.txt")).expect("b");
    std::fs::write(root.join("added.txt"), "x\n").expect("added");
    git.run(root, &["add", "added.txt"], None).expect("add");
    std::fs::write(root.join("loose.txt"), "y\n").expect("loose");
    let all: Vec<String> = ["a.txt", "b.txt", "added.txt", "loose.txt"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    rollback(&git, root, &all).expect("rollback");
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).expect("a"),
        "one\n"
    );
    assert!(root.join("b.txt").is_file());
    assert!(!root.join("loose.txt").exists());
    // The added file is no longer tracked, and still on disk.
    assert_eq!(
        paths(&git, root),
        vec![("added.txt".to_string(), State::Unversioned)]
    );
}

#[test]
fn diffs_show_what_a_commit_would_change() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    std::fs::write(root.join("a.txt"), "one\nmore\n").expect("a");
    std::fs::write(root.join("new.txt"), "fresh\n").expect("new");
    let shown = diff(&git, root, &["a.txt".into(), "new.txt".into()]).expect("diff");
    assert!(shown.contains("+more"), "{shown}");
    assert!(shown.contains("+++ b/new.txt\n+fresh\n"), "{shown}");
    let only = diff(&git, root, &["new.txt".into()]).expect("diff");
    assert!(!only.contains("+more"));
    assert_eq!(
        diff(&git, root, &["gone.txt".into()])
            .expect_err("unknown")
            .code(),
        "git.change-unknown"
    );
}

#[test]
fn a_commit_names_the_issue_of_its_branch() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let scratch = temp.path().join(".git/devforge-scratch");
    assert_eq!(issue_of(&git, root, "main"), None);
    let key = "branch.main.devforgeIssue";
    git.run(root, &["config", key, "#12"], None)
        .expect("config");
    assert_eq!(issue_of(&git, root, "main").as_deref(), Some("#12"));
    let mut text = String::new();
    let mut message = |given: &str| {
        text.push('x');
        std::fs::write(root.join("a.txt"), &text).expect("a");
        let args = CommitArgs {
            message: given.into(),
            paths: vec!["a.txt".into()],
            amend: false,
            issue: Some("#12".into()),
        };
        commit(&git, root, &args, &scratch).expect("commit");
        last_message(&git, root).expect("message")
    };
    assert_eq!(message("Fix it"), "Fix it\n\nRefs: #12");
    assert_eq!(message("Fix it (#12)"), "Fix it (#12)");
    assert_eq!(message("Not #123"), "Not #123\n\nRefs: #12");
    assert_eq!(
        message("Fix\n\nWhy.\n\nReviewed-by: Bo <b@c.d>"),
        "Fix\n\nWhy.\n\nReviewed-by: Bo <b@c.d>\nRefs: #12"
    );
    // Anything else in the settings is no issue.
    git.run(root, &["config", key, "x y"], None)
        .expect("config");
    assert_eq!(issue_of(&git, root, "main"), None);
}

#[test]
fn pictures_are_compared_as_pictures() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    std::fs::write(root.join("new.PNG"), [137u8, 80, 0, 1]).expect("picture");
    let compared = compare(&git, root, "new.PNG").expect("compare");
    assert_eq!(compared["before"], Value::Null);
    assert_eq!(
        compared["after"],
        json!({ "type": "image/png", "data": "iVAAAQ==" })
    );
    git.run(root, &["add", "-A"], None).expect("add");
    git.run(root, &["commit", "-q", "-m", "picture"], None)
        .expect("commit");
    let at = crate::history::compare_at(&git, root, &head(&git, root), "new.PNG", None);
    assert_eq!(at.expect("compare")["after"]["data"], "iVAAAQ==");
    std::fs::remove_file(root.join("new.PNG")).expect("remove");
    let gone = compare(&git, root, "new.PNG").expect("compare");
    assert_eq!(gone["before"]["type"], "image/png");
    assert_eq!(gone["after"], Value::Null);
}

fn head(git: &Git, root: &Path) -> String {
    let head = git.text(root, &["rev-parse", "HEAD"], None).expect("head");
    head.trim().to_string()
}
