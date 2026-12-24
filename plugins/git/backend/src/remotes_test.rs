use std::cell::Cell;
use std::path::Path;

use super::*;

#[test]
fn only_https_remotes_have_a_host_to_sign_in_to() {
    assert_eq!(
        https_host("https://github.com/a/b.git").as_deref(),
        Some("github.com")
    );
    assert_eq!(
        https_host("https://ann@Git.Example.com:8443/g/p").as_deref(),
        Some("git.example.com")
    );
    assert_eq!(https_host("git@github.com:a/b.git"), None);
    assert_eq!(https_host("ssh://git@github.com/a/b"), None);
}

#[test]
fn a_host_s_credential_is_asked_for_once() {
    let asked = Cell::new(0);
    let auth = Auth::new(|host| {
        asked.set(asked.get() + 1);
        (host == "github.com").then(|| ("x".to_string(), "t".to_string()))
    });
    assert!(auth.for_url("https://github.com/a/b").is_some());
    assert!(auth.for_url("https://github.com/c/d").is_some());
    assert!(auth.for_url("https://gitee.com/c/d").is_none());
    assert_eq!(asked.get(), 2);
    assert!(auth.for_url("/local/path").is_none());
}

fn git_in(git: &Git, dir: &Path, args: &[&str]) -> String {
    let mut all = vec![
        "-c",
        "user.name=Ann",
        "-c",
        "user.email=a@example.com",
        "-c",
        "commit.gpgsign=false",
    ];
    all.extend_from_slice(args);
    git.text(dir, &all, None).expect("git")
}

#[test]
fn branches_go_to_their_remote_and_come_back() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let remote = temp.path().join("remote.git");
    std::fs::create_dir_all(&remote).expect("remote");
    git_in(&git, &remote, &["init", "-q", "--bare", "-b", "main"]);
    let mine = temp.path().join("mine");
    let theirs = temp.path().join("theirs");
    for dir in [&mine, &theirs] {
        std::fs::create_dir_all(dir).expect("dir");
        git_in(&git, dir, &["init", "-q", "-b", "main"]);
        git_in(
            &git,
            dir,
            &["remote", "add", "origin", &remote.display().to_string()],
        );
    }
    std::fs::write(mine.join("a.txt"), "one\n").expect("a");
    git_in(&git, &mine, &["add", "-A"]);
    git_in(&git, &mine, &["commit", "-q", "-m", "First"]);

    // A branch without an upstream goes under its own name and gets one.
    let first = outgoing(&git, &mine).expect("outgoing");
    assert_eq!(
        (&first["isNew"], &first["total"], &first["branch"]),
        (&json!(true), &json!(1), &json!("main"))
    );
    assert_eq!(first["commits"][0]["subject"], "First");
    let pushed = push(&git, &mine, false, &Auth::none()).expect("push");
    let nothing = outgoing(&git, &mine).expect("outgoing");
    assert_eq!(
        (&nothing["isNew"], &nothing["total"]),
        (&json!(false), &json!(0))
    );
    assert_eq!(pushed, json!({"remote": "origin", "branch": "main"}));
    assert_eq!(
        git_in(&git, &mine, &["config", "branch.main.merge"]).trim(),
        "refs/heads/main"
    );

    // The other clone fetches it, takes it as its branch's upstream and pulls.
    fetch(&git, &theirs, &Auth::none()).expect("fetch");
    git_in(
        &git,
        &theirs,
        &["checkout", "-q", "-B", "main", "--track", "origin/main"],
    );
    std::fs::write(mine.join("a.txt"), "one\ntwo\n").expect("a");
    git_in(&git, &mine, &["commit", "-q", "-am", "Second"]);
    push(&git, &mine, false, &Auth::none()).expect("push again");
    assert_eq!(
        pull(&git, &theirs, false, &Auth::none()).expect("pull"),
        json!({"conflicts": false})
    );
    assert_eq!(
        std::fs::read_to_string(theirs.join("a.txt")).expect("read"),
        "one\ntwo\n"
    );

    // Both change the same line: the pull stops on the conflict.
    std::fs::write(mine.join("a.txt"), "one\nmine\n").expect("a");
    git_in(&git, &mine, &["commit", "-q", "-am", "Mine"]);
    push(&git, &mine, false, &Auth::none()).expect("push mine");
    std::fs::write(theirs.join("a.txt"), "one\ntheirs\n").expect("a");
    git_in(&git, &theirs, &["commit", "-q", "-am", "Theirs"]);
    let refused = push(&git, &theirs, false, &Auth::none()).expect_err("behind");
    assert_eq!(refused.code(), "git.failed");
    fetch(&git, &theirs, &Auth::none()).expect("fetch");
    let diverged = outgoing(&git, &theirs).expect("outgoing");
    assert_eq!(diverged["behind"], 1);
    assert_eq!(diverged["commits"][0]["subject"], "Theirs");
    assert_eq!(
        pull(&git, &theirs, false, &Auth::none()).expect("pull"),
        json!({"conflicts": true})
    );

    // Forced, theirs takes the place of mine.
    crate::conflicts::abort(&git, &theirs).expect("abort");
    push(&git, &theirs, true, &Auth::none()).expect("force");
    assert_eq!(
        git_in(&git, &remote, &["log", "-1", "--format=%s", "main"]).trim(),
        "Theirs"
    );
}

#[test]
fn a_branch_with_nowhere_to_pull_from_says_so() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    git_in(&git, temp.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(temp.path().join("a"), "a").expect("a");
    git_in(&git, temp.path(), &["add", "-A"]);
    git_in(&git, temp.path(), &["commit", "-q", "-m", "a"]);
    assert_eq!(
        pull(&git, temp.path(), false, &Auth::none())
            .expect_err("no upstream")
            .code(),
        "git.no-upstream"
    );
    assert_eq!(
        push(&git, temp.path(), false, &Auth::none())
            .expect_err("no remote")
            .code(),
        "git.no-remote"
    );
}

#[test]
fn a_repository_is_cloned_into_the_folder_given() {
    let Ok(git) = Git::located() else {
        return;
    };
    let temp = tempfile::tempdir().expect("temp");
    let (from, to) = (temp.path().join("from"), temp.path().join("to"));
    std::fs::create_dir_all(&from).expect("from");
    std::fs::create_dir_all(&to).expect("to");
    git_in(&git, &from, &["init", "-q", "-b", "main"]);
    std::fs::write(from.join("a"), "a").expect("a");
    git_in(&git, &from, &["add", "-A"]);
    git_in(&git, &from, &["commit", "-q", "-m", "a"]);
    git_in(&git, &from, &["branch", "side"]);
    let options = |url: &str| CloneOptions {
        url: url.into(),
        branch: "side".into(),
        shallow: false,
        submodules: false,
    };
    for bad in ["", "--upload-pack=x"] {
        let refused = clone(&git, &to, &options(bad), &Auth::none()).expect_err(bad);
        assert_eq!(refused.code(), "git.url-invalid");
    }
    let missing = temp.path().join("missing").display().to_string();
    clone(&git, &to, &options(&missing), &Auth::none()).expect_err("missing");
    clone(
        &git,
        &to,
        &options(&from.display().to_string()),
        &Auth::none(),
    )
    .expect("clone");
    assert!(to.join("a").is_file());
    let head = git_in(&git, &to, &["symbolic-ref", "--short", "HEAD"]);
    assert_eq!(head.trim(), "side");
}
