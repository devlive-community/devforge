use devforge_protocol::{Client, ClientHello, PROTOCOL_VERSION, in_proc_pair, serve};
use serde_json::Value;

use super::{AppInfo, new_session};

#[test]
fn serves_app_info_after_the_handshake() {
    let (client, server) = in_proc_pair();
    let (session, router) = new_session();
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
}

#[test]
fn every_session_has_its_own_id() {
    let (first, _) = new_session();
    let (second, _) = new_session();
    assert_ne!(format!("{first:?}"), format!("{second:?}"));
}
