use serde_json::json;

use super::*;
use crate::tests::{FakeHost, project, run as git_run};

#[test]
fn a_pull_request_is_opened_from_a_pushed_branch() {
    let (_temp, root) = project(&[("origin", "https://github.com/me/app.git")]);
    let git = Git::located().expect("git");
    for (key, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.com"),
        ("commit.gpgsign", "false"),
    ] {
        git_run(&root, &["config", key, value]);
    }
    let commit = |text: &str| git_run(&root, &["commit", "-q", "--allow-empty", "-m", text]);
    commit("first");
    git_run(&root, &["checkout", "-q", "-b", "work"]);
    let host = FakeHost::default()
        .answer(
            "/repos/me/app/pulls",
            201,
            json!({ "number": 7, "title": "Do it", "state": "open",
                    "html_url": "https://github.com/me/app/pull/7" }),
        )
        .answer("/repos/me/app", 200, json!({ "default_branch": "main" }));
    let open = |input: Value| {
        run(
            json!({ "tool": "create_pull_request", "input": input, "workspace": root }),
            &git,
            &host,
        )
    };
    let input = json!({ "title": "Do it", "body": "Why" });
    let code = |input: &Value| open(input.clone()).expect_err("refused").code().to_string();
    assert_eq!(code(&input), "vcs-hosting.not-pushed");
    // As a push leaves it.
    git_run(&root, &["config", "branch.work.remote", "origin"]);
    git_run(&root, &["config", "branch.work.merge", "refs/heads/work"]);
    git_run(&root, &["update-ref", "refs/remotes/origin/work", "HEAD"]);
    assert_eq!(code(&input), "vcs-hosting.sign-in-needed");
    host.set_secret("token:github.com", "t").expect("secret");
    let same = json!({ "title": "x", "base": "work" });
    assert_eq!(code(&same), "vcs-hosting.same-branch");
    assert_eq!(
        open(input.clone()).expect("open")["text"],
        "Opened #7 from work into main: https://github.com/me/app/pull/7"
    );
    let sent = host.sent.lock().expect("sent").pop().expect("request");
    let body: Value = serde_json::from_str(&sent.body.expect("body")).expect("json");
    assert_eq!(sent.method, "POST");
    assert_eq!(
        body,
        json!({ "title": "Do it", "body": "Why", "head": "work", "base": "main", "draft": false })
    );
    commit("not pushed");
    assert_eq!(code(&input), "vcs-hosting.not-pushed");
}

#[test]
fn an_answer_goes_to_the_comment_or_to_the_whole() {
    let remotes = [
        ("origin", "https://github.com/me/app.git"),
        ("upstream", "https://github.com/team/app.git"),
    ];
    let (_temp, root) = project(&remotes);
    let git = Git::located().expect("git");
    let host = FakeHost::default()
        .answer(
            "/pulls/7/comments/42/replies",
            201,
            json!({ "id": 1, "body": "Done" }),
        )
        .answer(
            "/issues/7/comments",
            201,
            json!({ "id": 2, "body": "Done" }),
        );
    let say = |input: Value| {
        run(
            json!({ "tool": "answer_pull_request", "input": input, "workspace": root }),
            &git,
            &host,
        )
    };
    let code = |input: Value| say(input).expect_err("refused").code().to_string();
    let whole = json!({ "number": 7, "text": "Done" });
    assert_eq!(code(whole.clone()), "vcs-hosting.sign-in-needed");
    host.set_secret("token:github.com", "t").expect("secret");
    assert_eq!(
        code(json!({ "number": 7, "text": " " })),
        "vcs-hosting.comment-empty"
    );
    let thread = |thread: &str| json!({ "number": 7, "thread": thread, "text": "Done" });
    assert_eq!(code(thread("4/2")), "vcs-hosting.reply-unsupported");
    assert!(host.sent.lock().expect("sent").is_empty());
    let last = || {
        host.sent
            .lock()
            .expect("sent")
            .last()
            .expect("sent")
            .url
            .clone()
    };
    assert_eq!(
        say(thread("42")).expect("said")["text"],
        "Answered the comment on #7."
    );
    assert!(
        last().ends_with("/repos/team/app/pulls/7/comments/42/replies"),
        "{}",
        last()
    );
    assert_eq!(say(whole).expect("said")["text"], "Commented on #7.");
    let own = json!({ "number": 7, "text": "Done", "remote": "origin" });
    say(own).expect("said");
    assert!(last().contains("/repos/me/app/"), "{}", last());
}
