use serde_json::json;

use super::{built, port_of};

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

#[test]
fn only_code_without_errors_is_put_into_the_program() {
    built(&json!(1)).expect("built");
    for (status, code) in [
        (json!(2), "java-debug.build-errors"),
        (json!(0), "java-debug.build-failed"),
        (json!(3), "java-debug.build-failed"),
        (json!(null), "java-debug.build-failed"),
    ] {
        assert_eq!(built(&status).expect_err("not built").code(), code);
    }
}
