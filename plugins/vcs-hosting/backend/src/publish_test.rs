use std::path::PathBuf;

use serde_json::{Value, json};

use super::*;
use crate::handle;
use crate::tests::{FakeHost, project, run};

fn signed_in(host: FakeHost, service: Service, at: &str) -> FakeHost {
    accounts::remember(&host, service, at, "me", "t").expect("account");
    host
}

fn call(root: &Path, host: &FakeHost, method: &str, params: Value) -> Result<Value> {
    handle(root, method, params, &Git::located().expect("git"), host)
}

fn commit(root: &Path) {
    std::fs::write(root.join("a.txt"), "one\n").expect("write");
    run(root, &["add", "a.txt"]);
    let me = ["-c", "user.name=Me", "-c", "user.email=me@example.com"];
    let mut args = me.to_vec();
    args.extend(["-c", "commit.gpgsign=false", "commit", "-q", "-m", "one"]);
    run(root, &args);
}

/// A bare repository the service hands out, standing in for its git server.
fn served(temp: &Path) -> PathBuf {
    let served = temp.join("served.git");
    std::fs::create_dir(&served).expect("dir");
    run(&served, &["init", "-q", "--bare", "-b", "main"]);
    served
}

#[test]
fn a_repository_is_put_on_the_service_with_its_branch() {
    let (temp, root) = project(&[("origin", "/srv/backup.git")]);
    commit(&root);
    let served = served(temp.path());
    let host = signed_in(
        FakeHost::default().answer(
            "/user/repos",
            201,
            json!({ "html_url": "https://github.com/me/app", "clone_url": served }),
        ),
        Service::GitHub,
        "github.com",
    );
    let listed = call(&root, &host, "publishable", Value::Null).expect("publishable");
    assert_eq!(
        listed,
        json!({
            "folders": [{ "root": root, "name": "app", "proposed": "app", "repository": true,
                          "commits": true, "branch": "main" }],
            "accounts": [{ "service": "github", "host": "github.com", "login": "me" }],
        })
    );
    let params = json!({ "root": root, "host": "github.com", "name": "app", "private": true,
                         "description": " An app " });
    let done = call(&root, &host, "publish", params).expect("publish");
    // The name origin is taken by a remote of another kind.
    assert_eq!(
        done,
        json!({ "url": "https://github.com/me/app", "remote": "github", "branch": "main",
                "pushed": true, "problem": null })
    );
    let sent = host.sent.lock().expect("sent");
    let body: Value = serde_json::from_str(sent[0].body.as_deref().expect("body")).expect("json");
    assert_eq!(
        body,
        json!({ "name": "app", "description": "An app", "private": true })
    );
    let git = Git::located().expect("git");
    let head = git.run(&root, &["rev-parse", "HEAD"]).expect("head");
    assert_eq!(
        git.run(&served, &["rev-parse", "main"]).expect("there"),
        head
    );
    let follows = ["rev-parse", "--abbrev-ref", "@{upstream}"];
    assert_eq!(git.run(&root, &follows).expect("follows"), "github/main");
}

#[test]
fn a_folder_without_a_repository_gets_one_and_its_files_are_left_alone() {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path().join("我的 my app");
    std::fs::create_dir(&root).expect("dir");
    std::fs::write(root.join(".env"), "SECRET=1\n").expect("write");
    let host = signed_in(
        FakeHost::default().answer(
            "/api/v4/projects",
            201,
            json!({ "web_url": "https://gitlab.com/team/my-app",
                    "http_url_to_repo": "https://gitlab.com/team/my-app.git" }),
        ),
        Service::GitLab,
        "gitlab.com",
    );
    let listed = call(&root, &host, "publishable", Value::Null).expect("publishable");
    assert_eq!(listed["folders"][0]["proposed"], "my-app");
    assert_eq!(listed["folders"][0]["repository"], false);
    let params = json!({ "root": root, "host": "gitlab.com", "name": "my-app", "private": false,
                         "owner": "7" });
    let done = call(&root, &host, "publish", params.clone()).expect("publish");
    assert_eq!(
        (&done["remote"], &done["pushed"]),
        (&json!("origin"), &json!(false))
    );
    assert_eq!(done["problem"], Value::Null);
    let git = Git::located().expect("git");
    assert_eq!(
        git.run(&root, &["status", "--porcelain"]).expect("status"),
        "?? .env"
    );
    {
        let sent = host.sent.lock().expect("sent");
        let body = sent[0].body.as_deref().expect("body");
        let body: Value = serde_json::from_str(body).expect("json");
        assert_eq!(
            (&body["namespace_id"], &body["visibility"]),
            (&json!(7), &json!("public"))
        );
    }
    // It is there now.
    let again = call(&root, &host, "publish", params).expect_err("again");
    assert_eq!(again.code(), "vcs-hosting.published");
}

#[test]
fn what_stands_in_the_way_is_told_before_anything_is_made() {
    let (_temp, root) = project(&[]);
    commit(&root);
    let params =
        |name: &str| json!({ "root": root, "host": "gitee.com", "name": name, "private": true });
    let nobody = FakeHost::default();
    let error = call(&root, &nobody, "publish", params("app")).expect_err("nobody");
    assert_eq!(error.code(), "vcs-hosting.sign-in-needed");
    let host = signed_in(
        FakeHost::default().answer("/user/repos", 422, json!({ "message": "taken" })),
        Service::Gitee,
        "gitee.com",
    );
    for name in ["", "a b", ".hidden", "a.git", "../a"] {
        let error = call(&root, &host, "publish", params(name)).expect_err(name);
        assert_eq!(error.code(), "vcs-hosting.name-invalid", "{name}");
    }
    let error = call(&root, &host, "publish", params("app")).expect_err("taken");
    assert_eq!(error.code(), "vcs-hosting.failed");
    let git = Git::located().expect("git");
    assert!(git.remotes(&root).expect("remotes").is_empty());
}

#[test]
fn a_project_whose_commits_could_not_be_sent_is_told_with_the_reason() {
    let (temp, root) = project(&[]);
    commit(&root);
    let gone = temp.path().join("gone.git");
    let host = signed_in(
        FakeHost::default().answer(
            "/orgs/team/repos",
            201,
            json!({ "html_url": "https://gitee.com/team/app.git", "clone_url": gone }),
        ),
        Service::Gitee,
        "gitee.com",
    );
    let params = json!({ "root": root, "host": "gitee.com", "name": "app", "private": true,
                         "owner": "team" });
    let done = call(&root, &host, "publish", params).expect("publish");
    assert_eq!(done["url"], "https://gitee.com/team/app");
    assert_eq!(done["pushed"], false);
    assert_eq!(done["problem"]["code"], "vcs-hosting.git-failed");
}

#[test]
fn organizations_are_listed() {
    let host = signed_in(
        FakeHost::default().answer("/groups?", 200, json!([{ "id": 7, "full_path": "a/b" }])),
        Service::GitLab,
        "gitlab.com",
    );
    let (_temp, root) = project(&[]);
    let listed = call(&root, &host, "owners", json!({ "host": "gitlab.com" })).expect("owners");
    assert_eq!(listed, json!({ "owners": [{ "id": "7", "name": "a/b" }] }));
}
