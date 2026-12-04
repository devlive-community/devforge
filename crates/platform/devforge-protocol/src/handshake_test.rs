use serde_json::{Value, json};

use super::{INITIALIZE, PROTOCOL_VERSION, ServerHello, Session, SessionState};
use crate::{Message, RequestId};

fn session() -> Session {
    Session::new(
        "s-1",
        "2027.1.0",
        ["binaryChannel".to_string(), "streams".to_string()],
    )
}

fn hello(version: &str, capabilities: &[&str]) -> Value {
    json!({
        "protocolVersion": version,
        "clientName": "desktop",
        "clientVersion": "2027.1.0",
        "locale": "zh-CN",
        "capabilities": capabilities,
    })
}

#[test]
fn negotiates_version_and_capabilities() {
    let mut session = session();
    let response = session.handle_pre_ready(
        RequestId(1),
        INITIALIZE,
        &hello("1.7", &["streams", "themes"]),
    );
    let (_, outcome) = response.into_outcome().expect("response");
    let server: ServerHello = serde_json::from_value(outcome.expect("ok")).expect("hello");
    assert_eq!(
        server.protocol_version, PROTOCOL_VERSION,
        "lower minor wins"
    );
    assert_eq!(
        server.capabilities.into_iter().collect::<Vec<_>>(),
        ["streams"]
    );
    assert!(session.has_capability("streams"));
    assert!(!session.has_capability("binaryChannel"));
    assert!(matches!(session.state(), SessionState::Ready { locale, .. } if locale == "zh-CN"));

    let again = session.handle_pre_ready(RequestId(2), INITIALIZE, &hello("1.0", &[]));
    assert_eq!(error_code(again), "protocol.already-initialized");
}

#[test]
fn refuses_requests_before_the_handshake() {
    let mut session = session();
    let response = session.handle_pre_ready(RequestId(1), "editor/open", &json!({}));
    assert_eq!(error_code(response), "protocol.not-initialized");
    assert!(!session.is_ready());
}

#[test]
fn rejects_incompatible_or_malformed_hellos() {
    let mut session = session();
    let response = session.handle_pre_ready(RequestId(1), INITIALIZE, &hello("2.0", &[]));
    assert_eq!(error_code(response), "protocol.version.unsupported");
    let response =
        session.handle_pre_ready(RequestId(2), INITIALIZE, &json!({ "protocolVersion": "1" }));
    assert_eq!(error_code(response), "protocol.hello.invalid");
    assert!(!session.is_ready());
}

fn error_code(message: Message) -> String {
    let (_, outcome) = message.into_outcome().expect("response");
    outcome.expect_err("error").code().to_string()
}
