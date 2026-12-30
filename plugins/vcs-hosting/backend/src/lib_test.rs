use std::collections::BTreeMap;
use std::sync::Mutex;

use serde_json::json;

use super::*;

/// The IDE as the tests play it: canned answers by address, secrets in memory.
#[derive(Default)]
pub(crate) struct FakeHost {
    pub(crate) answers: Vec<(&'static str, u16, String)>,
    pub(crate) sent: Mutex<Vec<SendRequest>>,
    pub(crate) secrets: Mutex<BTreeMap<String, String>>,
    pub(crate) gitlab: Option<String>,
    pub(crate) client_ids: Vec<(crate::remote::Service, String)>,
}

impl FakeHost {
    pub(crate) fn answer(mut self, url_part: &'static str, status: u16, body: Value) -> Self {
        self.answers.push((url_part, status, body.to_string()));
        self
    }
}

impl Host for FakeHost {
    fn http(&self, request: &SendRequest) -> Result<Sent> {
        self.sent.lock().expect("sent").push(request.clone());
        let (_, status, body) = self
            .answers
            .iter()
            .find(|(part, _, _)| request.url.contains(part))
            .cloned()
            .unwrap_or(("", 404, "{}".into()));
        Ok(Sent {
            status,
            body,
            ..Default::default()
        })
    }

    fn secret(&self, name: &str) -> Result<Option<String>> {
        Ok(self.secrets.lock().expect("secrets").get(name).cloned())
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<()> {
        self.secrets
            .lock()
            .expect("secrets")
            .insert(name.into(), value.into());
        Ok(())
    }

    fn delete_secret(&self, name: &str) -> Result<()> {
        self.secrets.lock().expect("secrets").remove(name);
        Ok(())
    }

    fn gitlab(&self) -> Option<String> {
        self.gitlab.clone()
    }

    fn client_id(&self, service: crate::remote::Service) -> Option<String> {
        self.client_ids
            .iter()
            .find(|(of, _)| *of == service)
            .map(|(_, id)| id.clone())
    }
}

pub(crate) fn run(root: &Path, args: &[&str]) {
    Git::located().expect("git").run(root, args).expect("git");
}

/// A project that is a repository with `remotes`.
pub(crate) fn project(remotes: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path().join("app");
    std::fs::create_dir(&root).expect("dir");
    run(&root, &["init", "-q", "-b", "main"]);
    for (name, url) in remotes {
        run(&root, &["remote", "add", name, url]);
    }
    (temp, root)
}

fn call(root: &Path, host: &FakeHost, method: &str, params: Value) -> Result<Value> {
    handle(root, method, params, &Git::located().expect("git"), host)
}

#[test]
fn hosted_remotes_are_listed_and_others_left_out() {
    let (_temp, root) = project(&[
        ("origin", "git@github.com:me/app.git"),
        ("mirror", "/srv/app.git"),
        ("corp", "https://git.corp.com/team/app"),
    ]);
    let host = FakeHost {
        gitlab: Some("https://git.corp.com".into()),
        ..Default::default()
    };
    host.set_secret("token:github.com", "t").expect("secret");
    let listed = call(&root, &host, "repositories", Value::Null).expect("repositories");
    let repositories = listed["repositories"].as_array().expect("list");
    assert_eq!(repositories.len(), 2);
    assert_eq!(
        (
            repositories[0]["service"].as_str(),
            repositories[0]["project"].as_str(),
            repositories[0]["signedIn"].as_bool()
        ),
        (Some("github"), Some("me/app"), Some(true))
    );
    assert_eq!(
        (
            repositories[1]["service"].as_str(),
            repositories[1]["signedIn"].as_bool()
        ),
        (Some("gitlab"), Some(false))
    );
    assert_eq!(repositories[0]["branch"], "main");
    assert_eq!(
        repositories[1]["tokenPage"],
        "https://git.corp.com/-/user_settings/personal_access_tokens"
    );
    assert_eq!(listed["unhosted"], 0);

    let (_other, plain) = project(&[("origin", "/srv/app.git")]);
    assert_eq!(
        call(&plain, &host, "repositories", Value::Null).expect("plain")["unhosted"],
        1
    );
}

#[test]
fn pull_requests_are_read_with_the_token_of_the_host() {
    let (_temp, root) = project(&[("origin", "https://github.com/me/app.git")]);
    let host = FakeHost::default()
        .answer(
            "/pulls?state=open",
            200,
            json!([{ "number": 4, "title": "Fix", "user": { "login": "ada" }, "state": "open" }]),
        )
        .answer(
            "/pulls/4/files",
            200,
            json!([{ "filename": "a.rs", "status": "modified", "additions": 2, "deletions": 1 }]),
        )
        .answer(
            "/issues/4/comments",
            200,
            json!([{ "user": { "login": "bob" }, "body": "ok" }]),
        )
        .answer(
            "/pulls/4",
            200,
            json!({ "number": 4, "title": "Fix", "body": "Why", "state": "open" }),
        );
    host.set_secret("token:github.com", "secret-token")
        .expect("secret");
    let target = json!({ "root": root, "remote": "origin" });

    let pulls = call(&root, &host, "pulls", target.clone()).expect("pulls");
    assert_eq!(pulls["pulls"][0]["author"], "ada");
    let sent = host.sent.lock().expect("sent")[0].clone();
    assert!(
        sent.headers
            .contains(&("Authorization".into(), "Bearer secret-token".into()))
    );

    let mut args = target.clone();
    args["number"] = json!(4);
    let pull = call(&root, &host, "pull", args).expect("pull");
    assert_eq!(
        (
            pull["pull"]["body"].as_str(),
            pull["files"][0]["additions"].as_u64(),
            pull["comments"][0]["author"].as_str()
        ),
        (Some("Why"), Some(2), Some("bob"))
    );
}

#[test]
fn tokens_are_kept_only_once_the_service_takes_them() {
    let (_temp, root) = project(&[("origin", "https://gitee.com/me/app.git")]);
    let refusing =
        FakeHost::default().answer("/user", 401, json!({ "message": "401 Unauthorized" }));
    let args = json!({ "root": root, "remote": "origin", "token": "bad" });
    assert_eq!(
        call(&root, &refusing, "signIn", args)
            .expect_err("refused")
            .code(),
        "vcs-hosting.unauthorized"
    );
    assert_eq!(refusing.secret("token:gitee.com").expect("secret"), None);

    let taking = FakeHost::default().answer("/user", 200, json!({ "login": "li" }));
    let args = json!({ "root": root, "remote": "origin", "token": " good " });
    assert_eq!(
        call(&root, &taking, "signIn", args).expect("signed in"),
        json!({ "login": "li" })
    );
    assert_eq!(
        taking.secret("token:gitee.com").expect("secret").as_deref(),
        Some("good")
    );
    call(
        &root,
        &taking,
        "signOut",
        json!({ "root": root, "remote": "origin" }),
    )
    .expect("out");
    assert_eq!(taking.secret("token:gitee.com").expect("secret"), None);
}

#[test]
fn links_lead_to_the_project_the_file_and_a_new_pull_request() {
    let (_temp, root) = project(&[("origin", "https://gitlab.com/group/app.git")]);
    std::fs::create_dir(root.join("src")).expect("dir");
    std::fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("write");
    run(
        &root,
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "add",
            ".",
        ],
    );
    run(
        &root,
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "-m",
            "one",
        ],
    );
    let head = Git::located()
        .expect("git")
        .run(&root, &["rev-parse", "HEAD"])
        .expect("head");
    let host = FakeHost::default();
    let links = call(
        &root,
        &host,
        "links",
        json!({ "root": root, "remote": "origin", "path": root.join("src/main.rs") }),
    )
    .expect("links");
    assert_eq!(links["project"], "https://gitlab.com/group/app");
    assert_eq!(
        links["file"],
        format!("https://gitlab.com/group/app/-/blob/{head}/src/main.rs")
    );
    assert_eq!(
        links["newPull"],
        "https://gitlab.com/group/app/-/merge_requests/new?merge_request%5Bsource_branch%5D=main"
    );
    let outside = call(
        &root,
        &host,
        "links",
        json!({ "root": root, "remote": "origin", "path": "/elsewhere/x.rs" }),
    )
    .expect("links");
    assert!(outside.get("file").is_none());
}

#[test]
fn only_the_project_s_repositories_and_remotes_are_asked_about() {
    let (_temp, root) = project(&[("origin", "https://github.com/me/app.git")]);
    let host = FakeHost::default();
    let other = tempfile::tempdir().expect("temp");
    let stranger = call(
        &root,
        &host,
        "pulls",
        json!({ "root": other.path(), "remote": "origin" }),
    );
    assert_eq!(
        stranger.expect_err("stranger").code(),
        "vcs-hosting.repository-unknown"
    );
    let missing = call(
        &root,
        &host,
        "pulls",
        json!({ "root": root, "remote": "fork" }),
    );
    assert_eq!(
        missing.expect_err("missing").code(),
        "vcs-hosting.remote-unknown"
    );
    let empty = call(
        &root,
        &host,
        "comment",
        json!({ "root": root, "remote": "origin", "number": 1, "body": "  " }),
    );
    assert_eq!(
        empty.expect_err("empty").code(),
        "vcs-hosting.comment-empty"
    );
    assert!(host.sent.lock().expect("sent").is_empty());
}

#[test]
fn a_conversation_kept_from_strangers_leaves_the_rest_shown() {
    let (_temp, root) = project(&[("origin", "https://gitlab.com/group/app.git")]);
    let host = FakeHost::default()
        .answer("/notes", 401, json!({ "message": "401 Unauthorized" }))
        .answer("/diffs", 200, json!([]))
        .answer(
            "/merge_requests/2",
            200,
            json!({ "iid": 2, "title": "T", "state": "opened" }),
        );
    let pull = call(
        &root,
        &host,
        "pull",
        json!({ "root": root, "remote": "origin", "number": 2 }),
    )
    .expect("pull");
    assert_eq!(pull["pull"]["number"], 2);
    assert_eq!(pull["files"], json!([]));
    assert_eq!(pull["comments"], Value::Null);
    assert_eq!(pull["commentsError"]["code"], "vcs-hosting.unauthorized");
}

#[test]
fn other_plugins_reach_pull_requests_through_the_service() {
    let (_temp, root) = project(&[("origin", "git@github.com:me/app.git")]);
    let host = FakeHost::default();
    let git = Git::located().expect("git");
    let listed =
        serve_pulls("repositories", json!({ "project": root }), &git, &host).expect("repositories");
    assert_eq!(listed["repositories"][0]["project"], "me/app");
    let host = host.answer(
        "/actions/runs?",
        200,
        json!({ "workflow_runs": [{ "id": 5, "name": "CI", "head_sha": "abc", "status": "completed", "conclusion": "failure" }] }),
    );
    let of = json!({ "project": root, "root": root, "remote": "origin", "revision": "abc" });
    let checks = serve_pulls("checks", of, &git, &host).expect("checks");
    assert_eq!(checks["checks"]["abc"]["state"], "failed");
    // Only what the service offers, and only for a project named in full.
    for (method, args, code) in [
        (
            "checkout",
            json!({ "project": root }),
            "plugin.service.unsupported",
        ),
        (
            "signIn",
            json!({ "project": root }),
            "plugin.service.unsupported",
        ),
        (
            "buildAgain",
            json!({ "project": root }),
            "plugin.service.unsupported",
        ),
        ("pulls", json!({}), "vcs-hosting.no-project"),
        (
            "pulls",
            json!({ "project": "relative/app" }),
            "vcs-hosting.no-project",
        ),
    ] {
        let error = serve_pulls(method, args, &git, &host).expect_err("refused");
        assert_eq!(error.code(), code, "{method}");
    }
}

#[test]
fn an_issue_is_listed_read_and_started() {
    let (_temp, root) = project(&[("origin", "git@github.com:me/app.git")]);
    run(&root, &["config", "user.name", "T"]);
    run(&root, &["config", "user.email", "t@example.com"]);
    run(&root, &["commit", "-q", "--allow-empty", "-m", "one"]);
    let one = json!({ "number": 7, "title": "Crash", "state": "open", "updated_at": "2" });
    let host = FakeHost::default()
        .answer("/user", 200, json!({ "login": "me" }))
        .answer("/issues/7/comments", 403, json!({ "message": "limit" }))
        .answer("/issues/7", 200, one.clone())
        .answer("/issues?", 200, json!([one]));
    let at = |more: Value| {
        let mut params = json!({ "root": root, "remote": "origin", "number": "7" });
        let all = params.as_object_mut().expect("an object");
        all.extend(more.as_object().expect("an object").clone());
        params
    };
    let found = call(&root, &host, "issues", at(json!({ "mine": true }))).expect("issues");
    assert_eq!(found["issues"][0]["branch"], "issue/7-crash");
    let asked = host
        .sent
        .lock()
        .expect("sent")
        .last()
        .expect("one")
        .url
        .clone();
    assert!(asked.ends_with("&assignee=me"), "{asked}");

    let read = call(&root, &host, "issue", at(json!({}))).expect("the issue");
    assert_eq!(read["commentsError"]["params"]["message"], "limit");
    assert_eq!(read["started"], Value::Null);
    let start = |branch: &str| call(&root, &host, "startIssue", at(json!({ "branch": branch })));
    assert_eq!(
        start("issue/7.x").expect("a branch"),
        json!({ "branch": "issue/7.x", "made": true })
    );
    let git = Git::located().expect("git");
    assert_eq!(git.branch(&root).as_deref(), Some("issue/7.x"));
    let key = "branch.issue/7.x.devforgeIssue";
    assert_eq!(git.run(&root, &["config", key]).expect("kept"), "#7");
    run(&root, &["checkout", "-q", "main"]);
    let read = call(&root, &host, "issue", at(json!({}))).expect("the issue");
    assert_eq!(read["started"], "issue/7.x");
    assert_eq!(start("issue/7.x").expect("the branch")["made"], false);
    for wrong in ["", "-x", "a b", "@{-1}"] {
        let error = start(wrong).expect_err(wrong);
        assert_eq!(error.code(), "vcs-hosting.branch-invalid", "{wrong}");
    }
}

#[test]
fn a_branch_starts_from_the_newest_state_of_the_remote() {
    let (_temp, root) = project(&[]);
    let theirs = root.with_file_name("theirs");
    std::fs::create_dir(&theirs).expect("dir");
    run(&theirs, &["init", "-q", "-b", "trunk"]);
    for dir in [&root, &theirs] {
        run(dir, &["config", "user.name", "T"]);
        run(dir, &["config", "user.email", "t@example.com"]);
        run(dir, &["commit", "-q", "--allow-empty", "-m", "one"]);
    }
    run(&theirs, &["commit", "-q", "--allow-empty", "-m", "newer"]);
    run(
        &root,
        &["remote", "add", "origin", &theirs.to_string_lossy()],
    );
    let git = Git::located().expect("git");
    git.start(&root, "origin", "issue/1", "#1", true, None)
        .expect("a branch");
    let subject = git.run(&root, &["log", "-1", "--format=%s"]).expect("log");
    assert_eq!(subject, "newer");
}

/// Answers a file of `MAX_LOG + 5` bytes as a server that knows ranges does.
struct LongLog;

impl Host for LongLog {
    fn http(&self, request: &SendRequest) -> Result<Sent> {
        let range = request.headers.iter().find(|(name, _)| name == "Range");
        Ok(match range {
            Some((_, range)) => Sent {
                status: 206,
                body: format!("the end, {range}"),
                ..Default::default()
            },
            None => Sent {
                status: 200,
                headers: vec![("content-length".into(), (MAX_LOG + 5).to_string())],
                body: "the beginning".into(),
                truncated: true,
                ..Default::default()
            },
        })
    }

    fn secret(&self, _: &str) -> Result<Option<String>> {
        Ok(None)
    }

    fn set_secret(&self, _: &str, _: &str) -> Result<()> {
        Ok(())
    }

    fn delete_secret(&self, _: &str) -> Result<()> {
        Ok(())
    }

    fn gitlab(&self) -> Option<String> {
        None
    }

    fn client_id(&self, _: crate::remote::Service) -> Option<String> {
        None
    }
}

#[test]
fn of_a_long_log_the_end_is_read() {
    let api = Api::new(crate::remote::Service::GitLab, "gitlab.com", None, None);
    let call = api.log("g/p", "3").expect("call");
    let (log, cut) = log_of(&LongLog, "gitlab.com", &call).expect("log");
    assert_eq!((log.as_str(), cut), ("the end, bytes=5-", true));
}
