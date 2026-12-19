use std::path::Path;

use super::*;

fn git(root: &Path, args: &[&str]) -> String {
    Git::located().expect("git").run(root, args).expect("git")
}

/// A repository with one commit on `main`, and a repository cloned from it (its `origin`).
fn server_and_clone() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let temp = tempfile::tempdir().expect("temp");
    let server = temp.path().join("server");
    std::fs::create_dir(&server).expect("dir");
    git(&server, &["init", "-q", "-b", "main"]);
    for (key, value) in [("user.name", "T"), ("user.email", "t@example.com")] {
        git(&server, &["config", key, value]);
    }
    std::fs::write(server.join("a.txt"), "one\n").expect("write");
    git(&server, &["add", "."]);
    git(&server, &["commit", "-q", "-m", "one"]);
    let clone = temp.path().join("clone");
    git(
        temp.path(),
        &["clone", "-q", server.to_str().expect("utf-8"), "clone"],
    );
    for (key, value) in [("user.name", "T"), ("user.email", "t@example.com")] {
        git(&clone, &["config", key, value]);
    }
    (temp, server, clone)
}

/// A commit on the server kept as the pull request `n`.
fn pull_request(server: &Path, n: u32, text: &str) -> String {
    git(server, &["checkout", "-q", "-B", &format!("work{n}")]);
    std::fs::write(server.join("a.txt"), text).expect("write");
    git(server, &["commit", "-q", "-am", text]);
    let head = git(server, &["rev-parse", "HEAD"]);
    git(
        server,
        &["update-ref", &format!("refs/pull/{n}/head"), &head],
    );
    git(server, &["checkout", "-q", "main"]);
    head
}

#[test]
fn remotes_come_with_origin_first() {
    let (_temp, _server, clone) = server_and_clone();
    git(
        &clone,
        &["remote", "add", "fork", "git@github.com:me/app.git"],
    );
    git(
        &clone,
        &[
            "remote",
            "add",
            "upstream",
            "https://github.com/them/app.git",
        ],
    );
    let remotes = Git::located()
        .expect("git")
        .remotes(&clone)
        .expect("remotes");
    let names: Vec<&str> = remotes.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["origin", "upstream", "fork"]);
    assert_eq!(remotes[2].1, "git@github.com:me/app.git");
}

#[test]
fn links_name_the_branch_when_it_is_on_the_remote() {
    let (_temp, _server, clone) = server_and_clone();
    let git_ = Git::located().expect("git");
    assert_eq!(git_.revision(&clone).expect("revision"), "main");
    git(&clone, &["checkout", "-q", "-b", "local-only"]);
    assert_eq!(
        git_.revision(&clone).expect("revision"),
        git(&clone, &["rev-parse", "HEAD"])
    );
}

#[test]
fn pull_requests_are_checked_out_and_moved_forward() {
    let (_temp, server, clone) = server_and_clone();
    let git_ = Git::located().expect("git");
    let first = pull_request(&server, 1, "two\n");
    git_.checkout(&clone, "origin", "refs/pull/1/head", "pr/1", None)
        .expect("checkout");
    assert_eq!(git_.branch(&clone).as_deref(), Some("pr/1"));
    assert_eq!(git(&clone, &["rev-parse", "HEAD"]), first);

    // The author pushes again; checking out once more moves the branch along.
    git(&server, &["checkout", "-q", "work1"]);
    std::fs::write(server.join("a.txt"), "three\n").expect("write");
    git(&server, &["commit", "-q", "-am", "three"]);
    let second = git(&server, &["rev-parse", "HEAD"]);
    git(&server, &["update-ref", "refs/pull/1/head", &second]);
    git_.checkout(&clone, "origin", "refs/pull/1/head", "pr/1", None)
        .expect("again");
    assert_eq!(git(&clone, &["rev-parse", "HEAD"]), second);

    // Commits of the user's own on the branch are never thrown away.
    std::fs::write(clone.join("b.txt"), "mine\n").expect("write");
    git(&clone, &["add", "."]);
    git(&clone, &["commit", "-q", "-m", "mine"]);
    git(&clone, &["checkout", "-q", "main"]);
    let refused = git_
        .checkout(&clone, "origin", "refs/pull/1/head", "pr/1", None)
        .expect_err("diverged");
    assert_eq!(refused.code(), "vcs-hosting.branch-diverged");
    assert_eq!(git_.branch(&clone).as_deref(), Some("main"));
}

#[test]
fn a_missing_pull_request_says_what_git_said() {
    let (_temp, _server, clone) = server_and_clone();
    let error = Git::located()
        .expect("git")
        .checkout(&clone, "origin", "refs/pull/9/head", "pr/9", None)
        .expect_err("missing");
    assert_eq!(error.code(), "vcs-hosting.git-failed");
}
