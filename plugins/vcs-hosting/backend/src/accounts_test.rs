use serde_json::json;

use super::*;
use crate::remote::Service;
use crate::tests::FakeHost;

fn ask(host: &FakeHost, sessions: &Sessions, method: &str, args: Value) -> Result<Value> {
    call(host, sessions, method, args)
}

#[test]
fn a_token_signs_in_once_the_service_takes_it_and_lends_itself_to_git() {
    let host = FakeHost::default().answer("api.github.com/user", 200, json!({"login": "ann"}));
    let sessions = Sessions::default();
    let account = ask(
        &host,
        &sessions,
        "tokenSignIn",
        json!({"service": "github", "token": " t0ken "}),
    )
    .expect("signed in");
    assert_eq!(
        account,
        json!({"id": "github.com", "host": "github.com", "login": "ann"})
    );
    assert_eq!(
        ask(&host, &sessions, "accounts", json!({"service": "github"})).expect("list"),
        json!([account])
    );
    assert_eq!(
        ask(&host, &sessions, "accounts", json!({"service": "gitee"})).expect("list"),
        json!([])
    );
    assert_eq!(
        ask(
            &host,
            &sessions,
            "credential",
            json!({"service": "github", "host": "github.com"})
        )
        .expect("credential"),
        json!({"username": "x-access-token", "password": "t0ken"})
    );

    ask(
        &host,
        &sessions,
        "signOut",
        json!({"service": "github", "id": "github.com"}),
    )
    .expect("signed out");
    assert_eq!(host.secret("token:github.com").expect("secret"), None);
    assert_eq!(
        ask(
            &host,
            &sessions,
            "credential",
            json!({"service": "github", "host": "github.com"})
        )
        .expect("credential"),
        Value::Null
    );
}

#[test]
fn a_refused_token_is_not_kept() {
    let host = FakeHost::default().answer("gitee.com/api/v5/user", 401, json!({"message": "bad"}));
    let refused = call(
        &host,
        &Sessions::default(),
        "tokenSignIn",
        json!({"service": "gitee", "token": "x"}),
    )
    .expect_err("refused");
    assert_eq!(refused.code(), "vcs-hosting.unauthorized");
    assert!(accounts(&host).is_empty());
}

#[test]
fn device_sign_in_is_offered_only_with_an_application() {
    let methods = |host: &FakeHost, args: Value| {
        ask(host, &Sessions::default(), "signInMethods", args).expect("methods")
    };
    let none = FakeHost::default();
    // Without a build's application, only a token signs in.
    if built_client_id(Service::GitHub).is_none() {
        assert_eq!(
            methods(&none, json!({"service": "github"}))["device"],
            json!(false)
        );
    }
    assert_eq!(
        methods(&none, json!({"service": "gitee"}))["device"],
        json!(false)
    );
    let set = FakeHost {
        client_ids: vec![(Service::GitLab, "id".into())],
        ..FakeHost::default()
    };
    let own = methods(
        &set,
        json!({"service": "gitlab", "host": "git.example.com"}),
    );
    assert_eq!(own["device"], json!(true));
    assert_eq!(
        own["tokenPage"],
        json!("https://git.example.com/-/user_settings/personal_access_tokens")
    );
}

#[test]
fn a_device_sign_in_waits_for_approval_then_keeps_the_token() {
    let host = FakeHost {
        client_ids: vec![(Service::GitLab, "app".into())],
        ..FakeHost::default()
    }
    .answer(
        "/oauth/authorize_device",
        200,
        json!({"device_code": "dc", "user_code": "ABCD-EFGH",
               "verification_uri": "https://gitlab.com/oauth/device", "interval": 5, "expires_in": 300}),
    )
    .answer("/oauth/token", 400, json!({"error": "authorization_pending"}));
    let sessions = Sessions::default();
    let started = ask(
        &host,
        &sessions,
        "deviceStart",
        json!({"service": "gitlab"}),
    )
    .expect("start");
    assert_eq!(started["userCode"], json!("ABCD-EFGH"));
    let session = started["session"].clone();
    let sent = host
        .sent
        .lock()
        .expect("sent")
        .last()
        .cloned()
        .expect("sent");
    assert_eq!(sent.url, "https://gitlab.com/oauth/authorize_device");
    assert!(
        sent.body
            .as_deref()
            .unwrap_or_default()
            .contains("client_id=app")
    );
    assert_eq!(
        ask(
            &host,
            &sessions,
            "devicePoll",
            json!({"service": "gitlab", "session": session})
        )
        .expect("poll"),
        json!({"status": "pending"})
    );

    let approved = FakeHost {
        client_ids: vec![(Service::GitLab, "app".into())],
        ..FakeHost::default()
    }
    .answer("/oauth/token", 200, json!({"access_token": "oauth-token"}))
    .answer("gitlab.com/api/v4/user", 200, json!({"username": "bob"}));
    let polled = ask(
        &approved,
        &sessions,
        "devicePoll",
        json!({"service": "gitlab", "session": session}),
    )
    .expect("poll");
    assert_eq!(polled["status"], json!("done"));
    assert_eq!(polled["account"]["login"], json!("bob"));
    assert_eq!(
        ask(
            &approved,
            &sessions,
            "credential",
            json!({"service": "gitlab", "host": "gitlab.com"})
        )
        .expect("credential"),
        json!({"username": "oauth2", "password": "oauth-token"})
    );
    // The session is over once it ended.
    assert_eq!(
        ask(
            &approved,
            &sessions,
            "devicePoll",
            json!({"service": "gitlab", "session": session})
        )
        .expect_err("over")
        .code(),
        "vcs-hosting.session-unknown"
    );
}
