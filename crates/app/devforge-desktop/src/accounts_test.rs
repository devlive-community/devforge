use std::sync::Mutex;

use devforge_base::PluginId;
use serde_json::json;

use super::*;

fn sample() -> PluginId {
    PluginId::parse("com.example.sample").expect("id")
}

fn def(id: &str, host: Option<&str>) -> ProviderDef {
    provider_def(
        &sample(),
        &json!({"id": id, "title": "account.x", "impl": "accounts", "host": host}),
    )
    .expect("def")
}

#[test]
fn contributions_are_read_and_qualified() {
    let github = def("github", Some("github.com"));
    assert_eq!(github.id, "com.example.sample.github");
    assert_eq!(github.service, "github");
    assert_eq!(github.host.as_deref(), Some("github.com"));
    assert_eq!(def("gitlab", Some("")).host, None);
    assert_eq!(
        provider_def(&sample(), &json!({"id": "x", "impl": "a"}))
            .expect_err("no title")
            .code(),
        "plugin.contribution.invalid"
    );
}

#[test]
fn accounts_are_listed_with_their_provider_and_calls_name_the_service() {
    let accounts = Accounts::default();
    accounts.add(def("github", Some("github.com")));
    accounts.add(def("gitlab", None));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&calls);
    accounts.set_caller(move |_, _, method, args| {
        seen.lock()
            .expect("lock")
            .push((method.to_string(), args.clone()));
        let service = args["service"].as_str().unwrap_or_default();
        Ok(match (method, service) {
            ("accounts", "github") => json!([{"id": "1", "host": "github.com", "login": "ann"}]),
            ("accounts", _) => json!("not a list"),
            _ => json!({"device": true, "tokenPage": null}),
        })
    });
    let listed = accounts.list();
    assert_eq!(listed.len(), 1, "a provider answering wrong is left out");
    assert_eq!(listed[0].provider, "com.example.sample.github");
    assert_eq!(listed[0].account.login, "ann");

    accounts
        .call_for_page(
            "com.example.sample.gitlab",
            "signInMethods",
            json!({"host": "https://Git.Example.com/"}),
        )
        .expect("call");
    let last = calls.lock().expect("lock").last().cloned().expect("call");
    assert_eq!(last.0, "signInMethods");
    assert_eq!(
        last.1,
        json!({"host": "git.example.com", "service": "gitlab"})
    );
    assert_eq!(
        accounts
            .call_for_page("com.example.sample.gitlab", "credential", json!({}))
            .expect_err("not for the page")
            .code(),
        "accounts.method-unknown"
    );
    assert_eq!(
        accounts
            .call_for_page("com.example.sample.none", "signOut", json!({}))
            .expect_err("unknown")
            .code(),
        "accounts.unknown"
    );
}

#[test]
fn the_first_provider_with_an_account_for_the_host_gives_the_credential() {
    let accounts = Accounts::default();
    accounts.add(def("github", Some("github.com")));
    accounts.add(def("gitlab", None));
    accounts.set_caller(|_, _, _, args| {
        Ok(match (args["service"].as_str(), args["host"].as_str()) {
            (Some("gitlab"), Some("git.example.com")) => {
                json!({"username": "oauth2", "password": "secret"})
            }
            _ => Value::Null,
        })
    });
    assert_eq!(
        accounts
            .credential("https://git.example.com")
            .expect("asked"),
        Some(Credential {
            username: "oauth2".into(),
            password: "secret".into()
        })
    );
    assert_eq!(accounts.credential("gitee.com").expect("asked"), None);
    accounts.remove_plugin(&sample());
    assert!(accounts.providers().is_empty());
}
