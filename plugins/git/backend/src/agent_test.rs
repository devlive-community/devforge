use serde_json::json;

use super::run;
use crate::git::Git;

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
        ask("git_push", json!({})).expect_err("unknown").code(),
        "plugin.extension.unsupported"
    );
}
