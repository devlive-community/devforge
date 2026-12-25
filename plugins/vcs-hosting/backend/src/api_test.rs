use serde_json::json;

use super::*;

fn header<'a>(call: &'a Call, name: &str) -> Option<&'a str> {
    call.headers
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

#[test]
fn each_service_is_asked_in_its_own_way() {
    let github = Api::new(Service::GitHub, "github.com", None, Some("gh".into()));
    let call = github.pulls("a/b", State::Open);
    assert_eq!(
        call.url,
        "https://api.github.com/repos/a/b/pulls?state=open&sort=updated&direction=desc&per_page=50"
    );
    assert_eq!(header(&call, "Authorization"), Some("Bearer gh"));
    assert_eq!(
        github.comments("a/b", 7).url,
        "https://api.github.com/repos/a/b/issues/7/comments?per_page=100"
    );

    let gitlab = Api::new(
        Service::GitLab,
        "git.corp.com",
        Some("https://git.corp.com/gitlab/"),
        Some("gl".into()),
    );
    let call = gitlab.files("group/sub/app", 3);
    assert_eq!(
        call.url,
        "https://git.corp.com/gitlab/api/v4/projects/group%2Fsub%2Fapp/merge_requests/3/diffs?per_page=100"
    );
    assert_eq!(header(&call, "Authorization"), Some("Bearer gl"));
    assert_eq!(gitlab.head_ref(3), "refs/merge-requests/3/head");
    assert_eq!(gitlab.branch(3), "mr/3");

    let gitee = Api::new(Service::Gitee, "gitee.com", None, Some("t&k".into()));
    let call = gitee.comment("a/b", 2, "LGTM");
    assert_eq!(call.method, "POST");
    assert_eq!(
        call.url,
        "https://gitee.com/api/v5/repos/a/b/pulls/2/comments?access_token=t%26k"
    );
    assert_eq!(call.body.as_deref(), Some(r#"{"body":"LGTM"}"#));
    assert_eq!(header(&call, "Content-Type"), Some("application/json"));

    let anonymous = Api::new(Service::GitLab, "gitlab.com", None, Some(" ".into()));
    assert_eq!(anonymous.user().headers.len(), 1);
}

#[test]
fn pages_are_linked_on_each_service() {
    let github = Api::new(Service::GitHub, "github.com", None, None);
    assert_eq!(
        github.file_page("a/b", "main", "src/My File.rs"),
        "https://github.com/a/b/blob/main/src/My%20File.rs"
    );
    assert_eq!(
        github.new_pull_page("a/b", "feat/x"),
        "https://github.com/a/b/compare/feat%2Fx?expand=1"
    );
    let gitlab = Api::new(Service::GitLab, "gitlab.com", None, None);
    assert_eq!(
        gitlab.file_page("g/a", "abc123", "README.md"),
        "https://gitlab.com/g/a/-/blob/abc123/README.md"
    );
    assert_eq!(gitlab.project_page("g/a"), "https://gitlab.com/g/a");
}

#[test]
fn pulls_read_the_same_from_every_service() {
    let github = json!([{
        "number": 12, "title": "Add x", "user": {"login": "ada"}, "state": "closed",
        "merged_at": "2026-01-02T00:00:00Z", "draft": false, "head": {"ref": "feat/x"},
        "base": {"ref": "main"}, "html_url": "https://github.com/a/b/pull/12",
        "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-02T00:00:00Z", "body": null
    }]);
    let read = pulls(Service::GitHub, &github);
    assert_eq!(read.len(), 1);
    assert_eq!(
        (
            read[0].number,
            read[0].state.as_str(),
            read[0].source.as_str(),
            read[0].body.as_str()
        ),
        (12, "merged", "feat/x", "")
    );

    let gitlab = json!({
        "iid": 3, "id": 999, "title": "Draft: y", "author": {"username": "bob"}, "state": "opened",
        "draft": true, "source_branch": "y", "target_branch": "develop",
        "web_url": "https://gitlab.com/g/a/-/merge_requests/3", "description": "Why"
    });
    let read = pull(Service::GitLab, &gitlab);
    assert_eq!(
        (
            read.number,
            read.author.as_str(),
            read.state.as_str(),
            read.draft,
            read.target.as_str(),
            read.body.as_str()
        ),
        (3, "bob", "open", true, "develop", "Why")
    );

    let gitee = json!({"number": 5, "title": "z", "user": {"login": "li"}, "state": "closed", "head": {"ref": "z"}, "base": {"ref": "master"}});
    assert_eq!(pull(Service::Gitee, &gitee).state, "closed");
}

#[test]
fn changed_files_and_comments_are_read() {
    let github = json!([
        {"filename": "b.rs", "previous_filename": "a.rs", "status": "renamed", "additions": 1, "deletions": 0},
        {"filename": "c.rs", "status": "removed", "additions": 0, "deletions": 9}
    ]);
    let read = files(Service::GitHub, &github);
    assert_eq!(read[0].previous.as_deref(), Some("a.rs"));
    assert_eq!((read[1].status.as_str(), read[1].deletions), ("deleted", 9));

    let gitee =
        json!([{"filename": "d.rs", "status": "modified", "additions": "4", "deletions": "2"}]);
    assert_eq!(
        (
            files(Service::Gitee, &gitee)[0].additions,
            files(Service::Gitee, &gitee)[0].deletions
        ),
        (4, 2)
    );

    let gitlab = json!([{
        "old_path": "e.rs", "new_path": "e.rs", "new_file": false, "deleted_file": false, "renamed_file": false,
        "diff": "--- a/e.rs\n+++ b/e.rs\n@@ -1,2 +1,2 @@\n-old\n+new\n+more\n same\n"
    }]);
    let read = files(Service::GitLab, &gitlab);
    assert_eq!(
        (
            read[0].status.as_str(),
            read[0].additions,
            read[0].deletions,
            read[0].previous.clone()
        ),
        ("modified", 2, 1, None)
    );
    assert!(read[0].patch.as_deref().is_some_and(|p| p.contains("+new")));
}

#[test]
fn each_files_patch_is_kept_as_the_service_writes_it() {
    let github = json!([
        {"filename": "a.rs", "status": "modified", "additions": 1, "deletions": 1, "patch": "@@ -1 +1 @@\n-a\n+b"},
        {"filename": "logo.png", "status": "added", "additions": 0, "deletions": 0}
    ]);
    let read = files(Service::GitHub, &github);
    assert_eq!(read[0].patch.as_deref(), Some("@@ -1 +1 @@\n-a\n+b"));
    assert_eq!(read[1].patch, None);
    let gitee = json!([{"filename": "d.rs", "status": "modified", "additions": "1", "deletions": "0",
        "patch": {"diff": "@@ -0,0 +1 @@\n+d", "new_path": "d.rs"}}]);
    assert_eq!(
        files(Service::Gitee, &gitee)[0].patch.as_deref(),
        Some("@@ -0,0 +1 @@\n+d")
    );

    let notes = json!([
        {"author": {"username": "bob"}, "body": "added 1 commit", "system": true, "created_at": "t1"},
        {"author": {"username": "ada"}, "body": "Looks good", "system": false, "created_at": "t2"}
    ]);
    assert_eq!(
        comments(Service::GitLab, &notes),
        [Comment {
            author: "ada".into(),
            body: "Looks good".into(),
            created: "t2".into()
        }]
    );
    assert_eq!(login(Service::GitHub, &json!({"login": "ada"})), "ada");
}

#[test]
fn refusals_carry_the_service_s_message() {
    let error = failure(
        "github.com",
        403,
        r#"{"message":"API rate limit exceeded"}"#,
    );
    assert_eq!(error.code(), "vcs-hosting.forbidden");
    assert!(format!("{error:?}").contains("API rate limit exceeded"));
    assert_eq!(
        failure("gitlab.com", 401, "{\"message\":\"401 Unauthorized\"}").code(),
        "vcs-hosting.unauthorized"
    );
    assert_eq!(
        failure("gitee.com", 404, "not json").code(),
        "vcs-hosting.not-found"
    );
    assert_eq!(failure("gitee.com", 500, "").code(), "vcs-hosting.failed");
}

#[test]
fn a_merge_request_is_opened_in_gitlabs_words() {
    let api = Api::new(Service::GitLab, "gitlab.com", None, Some("t".into()));
    let new = NewPull {
        title: "Do it".into(),
        body: "Why".into(),
        head: "work".into(),
        base: "main".into(),
        draft: true,
    };
    let call = api.create_pull("me/app", &new);
    assert_eq!(
        call.url,
        "https://gitlab.com/api/v4/projects/me%2Fapp/merge_requests"
    );
    let body: Value = serde_json::from_str(&call.body.expect("body")).expect("json");
    assert_eq!(
        body,
        json!({ "title": "Draft: Do it", "description": "Why",
                "source_branch": "work", "target_branch": "main" })
    );
    let refused = r#"{"message":"Validation Failed","errors":[{"message":"There is one"}]}"#;
    let error = failure("github.com", 422, refused);
    assert!(format!("{:?}", error.params()).contains("Validation Failed: There is one"));
}
