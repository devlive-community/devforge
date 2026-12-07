use devforge_protocol::{Client, ClientHello, PROTOCOL_VERSION, in_proc_pair, serve};
use serde_json::Value;

use std::path::PathBuf;
use std::sync::Arc;

use devforge_store::Store;

use super::{AppInfo, Core};
use crate::i18n::Translations;
use crate::projects::{ProjectInfo, Projects, Shell};
use crate::recent::RecentProjects;
use crate::workbench::Workbench;

#[derive(Debug)]
struct NoShell;

impl Shell for NoShell {
    fn pick_folder(&self) -> Option<PathBuf> {
        None
    }

    fn show_project(&self, _project: &ProjectInfo) -> devforge_base::Result<()> {
        Ok(())
    }
}

fn core() -> Core {
    let store = Arc::new(Store::in_memory().expect("store"));
    Core::new(
        Translations::new(vec!["en-US".into()]).expect("translations"),
        Workbench::new(),
        Projects::new(
            RecentProjects::new(store, None).expect("recent"),
            Arc::new(NoShell),
        ),
    )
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
    assert_eq!(workbench["toolWindows"], serde_json::json!([]));

    let recent = client
        .request("recentProjects/list", Value::Null, None)
        .expect("recent projects");
    assert_eq!(recent, serde_json::json!([]));
    let picked = client
        .request("project/pickAndOpen", Value::Null, None)
        .expect("pick");
    assert_eq!(picked, serde_json::json!({"project": null}));
}

#[test]
fn every_session_has_its_own_id() {
    let core = core();
    let (_, endpoint) = in_proc_pair();
    let (first, _) = core.session("welcome", &endpoint);
    let (second, _) = core.session("welcome", &endpoint);
    assert_ne!(format!("{first:?}"), format!("{second:?}"));
}
