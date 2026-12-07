use devforge_base::{Error, ParamValue};
use serde_json::{Value, json};

use super::{RpcError, RpcId, RpcMessage};

fn decode(value: Value) -> Result<RpcMessage, String> {
    RpcMessage::from_json(value).map_err(|e| {
        e.param("reason")
            .map(ToString::to_string)
            .unwrap_or_else(|| e.code().to_string())
    })
}

#[test]
fn round_trips_every_kind() {
    let messages = [
        RpcMessage::request(7, "plugin/activate", json!({ "a": 1 })),
        RpcMessage::notification("initialized", Value::Null),
        RpcMessage::response(RpcId::Text("x".into()), Ok(json!([1, 2]))),
        RpcMessage::response(
            RpcId::Number(3),
            Err(Error::new("vfs.not-found").with("path", "a.txt")),
        ),
    ];
    for message in messages {
        let decoded = RpcMessage::decode(&message.encode()).expect("decode");
        assert_eq!(decoded, message);
    }
    assert_eq!(
        RpcMessage::request(1, "m/x", Value::Null).to_json(),
        json!({ "jsonrpc": "2.0", "id": 1, "method": "m/x", "params": null })
    );
}

#[test]
fn rejects_malformed_messages() {
    assert_eq!(decode(json!([])), Err("\"not-an-object\"".into()));
    assert_eq!(decode(json!({ "method": "a" })), Err("\"version\"".into()));
    assert_eq!(
        decode(json!({ "jsonrpc": "2.0", "id": 1.5, "method": "a" })),
        Err("\"id\"".into())
    );
    assert_eq!(
        decode(json!({ "jsonrpc": "2.0", "id": null, "method": "a" })),
        Err("\"null-request-id\"".into())
    );
    assert_eq!(
        decode(json!({ "jsonrpc": "2.0", "method": 3 })),
        Err("\"method\"".into())
    );
    assert_eq!(
        decode(json!({ "jsonrpc": "2.0", "id": 1 })),
        Err("\"no-result-or-error\"".into())
    );
    assert_eq!(
        decode(json!({ "jsonrpc": "2.0", "result": 1 })),
        Err("\"no-method-or-id\"".into())
    );
    assert_eq!(
        RpcMessage::decode(b"{").expect_err("json").code(),
        "process.rpc.parse-error"
    );
    // A parse-error response names no request.
    assert_eq!(
        decode(json!({
            "jsonrpc": "2.0", "id": null,
            "error": { "code": -32700, "message": "parse error" }
        })),
        Ok(RpcMessage::Response {
            id: None,
            outcome: Err(RpcError {
                code: RpcError::PARSE_ERROR,
                message: "parse error".into(),
                data: None
            })
        })
    );
}

#[test]
fn maps_errors_both_ways() {
    let error = Error::new("maven.import.failed")
        .with("module", "core")
        .with("count", 3_i64);
    let wire = RpcError::from_error(&error);
    assert_eq!(wire.code, RpcError::APPLICATION);
    assert_eq!(wire.message, "maven.import.failed");
    assert_eq!(wire.into_error(), error);

    assert_eq!(
        RpcError::from_error(&Error::cancelled()).code,
        RpcError::CANCELLED
    );
    let bare = |code, data| RpcError {
        code,
        message: "boom".into(),
        data,
    };
    assert!(bare(RpcError::CANCELLED, None).into_error().is_cancelled());
    assert_eq!(
        bare(RpcError::METHOD_NOT_FOUND, None).into_error().code(),
        "process.rpc.method-not-found"
    );
    let other = bare(-1, Some(json!({ "code": "Not A Code" }))).into_error();
    assert_eq!(other.code(), "process.rpc.error");
    assert_eq!(other.param("rpc-code"), Some(&ParamValue::Int(-1)));
}
