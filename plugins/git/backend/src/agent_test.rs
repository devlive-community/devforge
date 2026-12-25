use serde_json::json;

use super::{act, asked, run};
use crate::git::Git;
use crate::remotes::Auth;

fn repository() -> Option<(tempfile::TempDir, Git)> {
    let git = Git::located().ok()?;
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path();
    let call = |args: &[&str]| git.run(root, args, None).expect("git");
    call(&["init", "-q", "-b", "main"]);
    call(&["config", "user.name", "Test"]);
    call(&["config", "user.email", "test@example.com"]);
    call(&["config", "commit.gpgsign", "false"]);
    std::fs::write(root.join("a.txt"), "one\n").expect("a");
    call(&["add", "-A"]);
    call(&["commit", "-q", "-m", "first"]);
    Some((temp, git))
}

#[test]
fn the_agent_reads_status_diff_and_log() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    std::fs::write(root.join("a.txt"), "one\ntwo\n").expect("a");
    std::fs::write(root.join("b.txt"), "new\n").expect("b");
    let ask = |tool: &str, input: serde_json::Value| {
        run(
            &git,
            json!({ "tool": tool, "input": input, "workspace": root }),
        )
    };
    let status = ask("git_status", json!({})).expect("status");
    let text = status["text"].as_str().expect("text");
    assert!(
        text.contains("## main") && text.contains(" M a.txt") && text.contains("?? b.txt"),
        "{text}"
    );
    let diff = ask("git_diff", json!({})).expect("diff");
    assert!(diff["text"].as_str().expect("text").contains("+two"));
    assert_eq!(diff["files"], json!(["a.txt"]));
    let staged = ask("git_diff", json!({ "staged": true })).expect("staged");
    assert_eq!(staged["text"], "(no differences)");
    let log = ask("git_log", json!({ "limit": 5 })).expect("log");
    assert!(log["text"].as_str().expect("text").contains("Test: first"));
    assert_eq!(
        ask("git_diff", json!({ "ref": "--output=/tmp/x" }))
            .expect_err("option")
            .code(),
        "git.agent-input-invalid"
    );
    assert_eq!(
        ask("git_reset", json!({})).expect_err("unknown").code(),
        "plugin.extension.unsupported"
    );
}

#[test]
fn the_agent_branches_commits_and_pushes_what_it_names() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let scratch = tempfile::tempdir().expect("scratch");
    let there = tempfile::tempdir().expect("remote");
    git.run(there.path(), &["init", "-q", "--bare"], None)
        .expect("bare");
    let url = there.path().display().to_string();
    git.run(root, &["remote", "add", "origin", &url], None)
        .expect("remote");
    std::fs::write(root.join("a.txt"), "two\n").expect("a");
    std::fs::create_dir(root.join("sub")).expect("sub");
    std::fs::write(root.join("sub/b.txt"), "b\n").expect("b");
    std::fs::write(root.join("other.txt"), "mine\n").expect("other");
    let ask = |tool: &str, input: serde_json::Value| {
        let args = json!({ "tool": tool, "input": input, "workspace": root });
        let wanted = asked(&args)?.expect("something to do");
        act(&git, &wanted, scratch.path(), &Auth::new(|_| None))
    };
    ask("git_new_branch", json!({ "name": "work" })).expect("branch");
    let done = ask(
        "git_commit",
        json!({ "message": "second", "paths": ["a.txt", "./sub"] }),
    )
    .expect("commit");
    let text = done["text"].as_str().expect("text");
    assert!(text.ends_with("2 file(s): a.txt, sub/b.txt"), "{text}");
    let left = git.text(root, &["status", "--short"], None).expect("left");
    assert_eq!(left.trim(), "?? other.txt");

    let code = |tool: &str, input| ask(tool, input).expect_err(tool).code().to_string();
    let commit = |path: &str| json!({ "message": "x", "paths": [path] });
    assert_eq!(code("git_commit", commit("a.txt")), "git.agent-unchanged");
    for path in ["../a.txt", ".", "/etc/hosts"] {
        assert_eq!(code("git_commit", commit(path)), "git.agent-path");
    }
    let elsewhere = json!({ "branch": "work", "repository": "none" });
    assert_eq!(code("git_push", elsewhere), "git.agent-repository");
    assert_eq!(
        code("git_push", json!({ "branch": "main" })),
        "git.agent-branch"
    );
    let pushed = ask("git_push", json!({ "branch": "work" })).expect("push");
    assert_eq!(pushed["text"], "Pushed 2 commit(s) to work on origin.");
    let read = json!({ "tool": "git_log", "input": {}, "workspace": root });
    assert!(asked(&read).expect("read").is_none());
}
