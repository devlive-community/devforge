use serde_json::json;

use super::port_of;

#[test]
fn the_session_is_reached_at_the_port_the_server_answers() {
    assert_eq!(port_of(&json!(51234)).expect("number"), 51234);
    assert_eq!(port_of(&json!(" 4711 ")).expect("text"), 4711);
    for wrong in [
        json!(null),
        json!(0),
        json!(70000),
        json!("x"),
        json!({ "port": 1 }),
    ] {
        assert_eq!(
            port_of(&wrong).expect_err("no port").code(),
            "java-debug.no-port",
            "{wrong}"
        );
    }
}
