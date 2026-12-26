use super::*;

const PATCH: &str = "--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,3 @@ top\n one\n-two\n+zwei\n three\n\\ No newline at end of file\n@@ -10 +10,2 @@\n ten\n+eleven\n";

#[test]
fn a_patch_is_read_line_by_line() {
    let rows = rows(PATCH);
    let told = |row: &Row| (row.kind, row.old, row.new, row.position);
    let told: Vec<_> = rows.iter().map(told).collect();
    assert_eq!(
        told,
        [
            ("hunk", None, None, 0),
            ("same", Some(1), Some(1), 1),
            ("deleted", Some(2), None, 2),
            ("added", None, Some(2), 3),
            ("same", Some(3), Some(3), 4),
            ("hunk", None, None, 6),
            ("same", Some(10), Some(10), 7),
            ("added", None, Some(11), 8),
        ]
    );
    assert_eq!(rows[3].text, "zwei");
    assert!(super::rows("").is_empty());
}

#[test]
fn comments_on_lines_are_gathered_by_thread() {
    let github = json!([
        { "id": 1, "path": "a.txt", "line": 4, "side": "RIGHT", "user": { "login": "ann" }, "body": "Why?", "created_at": "t" },
        { "id": 2, "path": "a.txt", "line": null, "side": "LEFT", "user": { "login": "bo" }, "body": "Gone", "created_at": "t" },
        { "id": 3, "path": "a.txt", "line": 4, "in_reply_to_id": 1, "user": { "login": "bo" }, "body": "Because", "created_at": "t" },
    ]);
    let found = threads(Service::GitHub, &github);
    assert_eq!(found.len(), 2);
    assert_eq!(
        (found[0].id.as_deref(), found[0].line, found[0].old),
        (Some("1"), Some(4), false)
    );
    assert_eq!(found[0].comments[1].body, "Because");
    assert_eq!((found[1].line, found[1].old), (None, true));

    let note = |body: &str, more: Value| {
        let mut note = json!({ "author": { "username": "ann" }, "body": body, "created_at": "t" });
        if let (Some(note), Some(more)) = (note.as_object_mut(), more.as_object()) {
            note.extend(more.clone());
        }
        note
    };
    let position =
        json!({ "new_path": "b.txt", "old_path": "a.txt", "new_line": null, "old_line": 7 });
    let gitlab = json!([
        { "id": "d0", "notes": [note("Hello", json!({}))] },
        { "id": "d1", "notes": [
            note("Keep it", json!({ "position": position, "resolved": true })),
            note("changed this line", json!({ "system": true })),
        ] },
    ]);
    let found = threads(Service::GitLab, &gitlab);
    assert_eq!(found.len(), 1);
    let first = &found[0];
    assert_eq!(
        (first.path.as_str(), first.line, first.old),
        ("a.txt", Some(7), true)
    );
    assert!(first.resolved && first.comments.len() == 1);

    let gitee = json!([{ "id": 5, "path": "a.txt", "position": "3", "new_line": "12", "user": { "login": "li" }, "body": "x" }]);
    let found = threads(Service::Gitee, &gitee);
    assert_eq!(
        (found[0].id.clone(), found[0].line, found[0].position),
        (None, Some(12), Some(3))
    );
}

#[test]
fn the_latest_opinion_of_each_reviewer_counts() {
    let review = |who: &str, state: &str| json!({ "user": { "login": who }, "state": state });
    let reviews = json!([
        review("ann", "CHANGES_REQUESTED"),
        review("bo", "APPROVED"),
        review("ann", "APPROVED"),
        review("ann", "COMMENTED"),
        review("cy", "CHANGES_REQUESTED"),
        review("bo", "DISMISSED"),
    ]);
    let told = |service, answer: &Value| -> Vec<(String, bool)> {
        let opinions = opinions(service, answer);
        opinions
            .into_iter()
            .map(|o| (o.author, o.approved))
            .collect()
    };
    let want = [("ann".to_string(), true), ("cy".to_string(), false)];
    assert_eq!(told(Service::GitHub, &reviews), want);
    let gitlab = json!({ "approved_by": [{ "user": { "username": "ann" } }] });
    assert_eq!(told(Service::GitLab, &gitlab), want[..1]);
    let gitee = json!({ "assignees": [{ "login": "ann", "accept": true }, { "login": "bo", "accept": false }] });
    assert_eq!(told(Service::Gitee, &gitee), want[..1]);
}

fn sent(call: &Call) -> Value {
    serde_json::from_str(call.body.as_deref().unwrap_or("null")).expect("JSON")
}

#[test]
fn each_service_is_asked_its_own_way() {
    let api = |service, host| Api::new(service, host, None, None);
    let (github, gitlab, gitee) = (
        api(Service::GitHub, "github.com"),
        api(Service::GitLab, "gitlab.com"),
        api(Service::Gitee, "gitee.com"),
    );
    let refs = Refs {
        head: "h".into(),
        base: "b".into(),
        start: "s".into(),
    };
    let place = Place {
        path: "b.txt".into(),
        previous: Some("a.txt".into()),
        old: Some(3),
        new: Some(4),
        position: 9,
    };
    let call = github.line_comment("me/app", 5, &refs, &place, "Why?");
    assert_eq!(
        call.url,
        "https://api.github.com/repos/me/app/pulls/5/comments"
    );
    assert_eq!(
        sent(&call),
        json!({ "body": "Why?", "commit_id": "h", "path": "b.txt", "line": 4, "side": "RIGHT" })
    );
    let deleted = Place {
        new: None,
        ..place.clone()
    };
    let call = github.line_comment("me/app", 5, &refs, &deleted, "Why?");
    assert_eq!(
        (sent(&call)["line"].clone(), sent(&call)["side"].clone()),
        (json!(3), json!("LEFT"))
    );

    let call = gitlab.line_comment("me/app", 5, &refs, &place, "Why?");
    assert!(
        call.url
            .ends_with("/projects/me%2Fapp/merge_requests/5/discussions")
    );
    let position = sent(&call)["position"].clone();
    assert_eq!(
        (position["old_line"].clone(), position["new_line"].clone()),
        (json!(3), json!(4))
    );
    assert_eq!(
        (position["old_path"].clone(), position["base_sha"].clone()),
        (json!("a.txt"), json!("b"))
    );
    let call = gitlab.line_comment("me/app", 5, &refs, &deleted, "Why?");
    assert!(sent(&call)["position"].get("new_line").is_none());
    assert_eq!(
        sent(&gitee.line_comment("me/app", 5, &refs, &place, "x"))["position"],
        9
    );

    let reply = github.reply("me/app", 5, "77", "So").expect("a call");
    assert!(reply.url.ends_with("/pulls/5/comments/77/replies"));
    let code = |result: Result<Call>| result.expect_err("refused").code().to_string();
    assert_eq!(
        code(gitee.reply("me/app", 5, "77", "So")),
        "vcs-hosting.reply-unsupported"
    );
    assert_eq!(
        code(github.reply("me/app", 5, "7/../8", "So")),
        "vcs-hosting.reply-unsupported"
    );

    let calls = gitlab
        .verdict("me/app", 5, Verdict::Approve, "h", "Fine")
        .expect("calls");
    assert_eq!((calls.len(), sent(&calls[0])), (2, json!({ "sha": "h" })));
    let refused = gitlab.verdict("me/app", 5, Verdict::RequestChanges, "h", "No");
    assert_eq!(
        refused.expect_err("refused").code(),
        "vcs-hosting.verdict-unsupported"
    );
    let calls = github
        .verdict("me/app", 5, Verdict::RequestChanges, "h", "No")
        .expect("calls");
    assert_eq!(sent(&calls[0])["event"], "REQUEST_CHANGES");

    let merge = gitlab.merge("me/app", 5, Method::Squash, "h");
    assert_eq!(
        (merge.method, sent(&merge)),
        ("PUT", json!({ "squash": true, "sha": "h" }))
    );
    assert_eq!(
        sent(&github.merge("me/app", 5, Method::Rebase, "h"))["merge_method"],
        "rebase"
    );
}
