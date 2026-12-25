use devforge_protocol::{Client, ClientHello, PROTOCOL_VERSION, in_proc_pair, serve};
use serde_json::Value;

use std::sync::Arc;

use super::{AppInfo, Core};
use crate::i18n::{PLATFORM, Translations};
use crate::settings::SettingsService;
use crate::testing::{FakeShell, projects};
use crate::workbench::Workbench;
use devforge_base::PluginId;

fn core() -> Core {
    Core::new(
        Translations::new(vec!["en-US".into()]).expect("translations"),
        Workbench::new(),
        projects(&Arc::new(FakeShell::default())),
        SettingsService::new(&PluginId::parse(PLATFORM).expect("id"), None).expect("settings"),
        Arc::new(devforge_store::Store::in_memory().expect("store")),
    )
    .expect("core")
}

#[test]
fn serves_app_info_after_the_handshake() {
    let (client, server) = in_proc_pair();
    let (session, router) = core().session("welcome", &server);
    serve(server, session, router);
    let client = Client::new(client, Box::new(|_| {}));
    let hello = ClientHello {
        protocol_version: PROTOCOL_VERSION,
        client_name: "test".into(),
        client_version: "0".into(),
        locale: "en".into(),
        capabilities: Default::default(),
    };
    let server_hello = client
        .request(
            "session/initialize",
            serde_json::to_value(hello).expect("hello"),
            None,
        )
        .expect("initialize");
    assert!(
        server_hello["sessionId"]
            .as_str()
            .is_some_and(|id| id.starts_with("desktop-"))
    );
    let info = client
        .request("app/info", Value::Null, None)
        .expect("app info");
    assert_eq!(
        info,
        serde_json::to_value(AppInfo::current()).expect("info")
    );
    assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));

    let state = client
        .request("i18n/state", Value::Null, None)
        .expect("i18n state");
    assert_eq!(state["locale"], "en");
    let bundle = client
        .request(
            "i18n/bundle",
            serde_json::json!({"plugin": "org.devlive.devforge.platform", "locale": "en"}),
            None,
        )
        .expect("bundle");
    assert_eq!(bundle["messages"]["app.name"], "DevForge");
    let error = client
        .request("i18n/setLocale", serde_json::json!({"locale": "xx"}), None)
        .expect_err("unknown locale");
    assert_eq!(error.code(), "i18n.locale.unavailable");

    let workbench = client
        .request("workbench/state", Value::Null, None)
        .expect("workbench state");
    assert_eq!(workbench["layout"]["left"]["size"], 280);
    // The platform's own: the run console, the debugger and the AI chat.
    let builtins: Vec<&str> = workbench["toolWindows"]
        .as_array()
        .expect("tool windows")
        .iter()
        .filter_map(|w| w["builtin"].as_str())
        .collect();
    assert!(
        [
            "run",
            "debug",
            "todo",
            "aiChat",
            "aiAgent",
            "aiExternalAgent"
        ]
        .iter()
        .all(|b| builtins.contains(b)),
        "{builtins:?}"
    );

    let recent = client
        .request("recentProjects/list", Value::Null, None)
        .expect("recent projects");
    assert_eq!(recent, serde_json::json!([]));
    let picked = client
        .request("project/pickAndOpen", Value::Null, None)
        .expect("pick");
    assert_eq!(picked, serde_json::json!({"project": null}));
    // What plugin windows ask for; nobody chose anything.
    for (method, params) in [
        ("shell/pickFile", Value::Null),
        ("shell/pickFolder", Value::Null),
        ("shell/saveFile", serde_json::json!({ "name": "rows.csv" })),
    ] {
        let chosen = client.request(method, params, None).expect("dialog");
        assert_eq!(chosen, serde_json::json!({"path": null}), "{method}");
    }
}

#[test]
fn every_session_has_its_own_id() {
    let core = core();
    let (_, endpoint) = in_proc_pair();
    let (first, _) = core.session("welcome", &endpoint);
    let (second, _) = core.session("welcome", &endpoint);
    assert_ne!(format!("{first:?}"), format!("{second:?}"));
}

#[test]
fn the_interface_language_follows_its_setting() {
    let core = core();
    assert_eq!(core.translations().state().preference, None);
    core.settings()
        .set(crate::settings::LANGUAGE, serde_json::json!("zh-CN"))
        .expect("set");
    let state = core.translations().state();
    assert_eq!(state.preference.as_deref(), Some("zh-CN"));
    assert_eq!(state.locale, "en", "no pack provides it here");
    core.settings()
        .set(crate::settings::LANGUAGE, serde_json::json!("system"))
        .expect("system");
    assert_eq!(core.translations().state().preference, None);
}
