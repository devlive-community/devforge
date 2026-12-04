use super::VersionInfo;

#[test]
fn renders_text_and_json() {
    let info = VersionInfo {
        product: "DevForge",
        version: "1.2.3",
        os: "macos",
        arch: "aarch64",
    };
    assert_eq!(info.render_text(), "DevForge 1.2.3 (macos-aarch64)");
    let json: serde_json::Value =
        serde_json::from_str(&info.render_json().expect("json")).expect("parse");
    assert_eq!(json["version"], "1.2.3");
    assert_eq!(json["arch"], "aarch64");
}

#[test]
fn current_uses_the_package_version() {
    assert_eq!(VersionInfo::current().version, env!("CARGO_PKG_VERSION"));
}
