use super::*;

fn api(service: Service, host: &str) -> Api {
    Api::new(service, host, None, None)
}

#[test]
fn each_service_lists_issues_in_its_own_way() {
    let urls = |api: Api, state, of| -> Vec<String> {
        let calls = api.issues("a/b", state, of);
        calls.into_iter().map(|call| call.url).collect()
    };
    assert_eq!(
        urls(api(Service::GitHub, "github.com"), State::Open, Some("me")),
        [
            "https://api.github.com/repos/a/b/issues?state=open&sort=updated&direction=desc&per_page=100&assignee=me"
        ]
    );
    assert_eq!(
        urls(api(Service::GitLab, "gitlab.com"), State::Open, Some("me")),
        [
            "https://gitlab.com/api/v4/projects/a%2Fb/issues?state=opened&order_by=updated_at&per_page=100&assignee_username=me"
        ]
    );
    let gitee = urls(api(Service::Gitee, "gitee.com"), State::Open, None);
    assert_eq!(gitee.len(), 2);
    assert!(gitee[1].contains("state=progressing"));
    assert_eq!(
        urls(api(Service::Gitee, "gitee.com"), State::All, None).len(),
        1
    );
    let gitlab = api(Service::GitLab, "gitlab.com");
    assert_eq!(
        gitlab.issue_comment("a/b", "7", "x").url,
        "https://gitlab.com/api/v4/projects/a%2Fb/issues/7/notes"
    );
    assert_eq!(
        gitlab.new_issue_page("a/b"),
        "https://gitlab.com/a/b/-/issues/new"
    );
}

#[test]
fn issues_read_the_same_from_every_service() {
    let github = json!([
        { "number": 7, "title": "It's broken: crash on start", "state": "open", "user": { "login": "ann" },
          "assignees": [{ "login": "me" }], "labels": [{ "name": "bug" }], "html_url": "u", "body": null },
        { "number": 8, "title": "A pull request", "state": "open", "pull_request": {} },
    ]);
    let found = issues(Service::GitHub, &github);
    assert_eq!(found.len(), 1);
    let one = &found[0];
    assert_eq!((one.number.as_str(), one.author.as_str()), ("7", "ann"));
    assert_eq!(
        (&one.assignees[..], &one.labels[..]),
        (&["me".to_string()][..], &["bug".to_string()][..])
    );
    assert_eq!(one.branch, "issue/7-it-s-broken-crash-on-start");

    let gitlab = json!({ "iid": 3, "id": 900, "title": "登录失败", "state": "opened", "author": { "username": "bo" },
        "assignees": [], "labels": ["ui"], "web_url": "w", "description": "d" });
    let one = issue(Service::GitLab, &gitlab);
    assert_eq!((one.state.as_str(), one.body.as_str()), ("open", "d"));
    assert_eq!((one.branch.as_str(), one.labels.len()), ("issue/3", 1));

    let gitee = json!({ "number": "I1ABC2", "title": "T", "state": "progressing", "user": { "login": "c" },
        "assignee": { "login": "me" }, "labels": [] });
    let one = issue(Service::Gitee, &gitee);
    assert_eq!(
        (one.number.as_str(), one.state.as_str()),
        ("I1ABC2", "progressing")
    );
    assert_eq!(one.assignees, ["me"]);
}

#[test]
fn only_numbers_go_into_addresses() {
    assert!(checked("12").is_ok() && checked("I1ABC2").is_ok());
    for wrong in ["", "../x", "1/notes", "1?x"] {
        let error = checked(wrong).expect_err(wrong);
        assert_eq!(error.code(), "vcs-hosting.issue-invalid");
    }
}
