use super::render;

#[test]
fn renders_every_protocol_type() {
    let output = render();
    for name in [
        "export type DfpError",
        "export type RequestId",
        "export type Message",
        "export type ClientHello",
        "export type ServerHello",
        "export const PROTOCOL_VERSION",
    ] {
        assert!(output.contains(name), "missing {name}:\n{output}");
    }
    assert!(!output.contains("bigint"), "ids are plain numbers");
}
