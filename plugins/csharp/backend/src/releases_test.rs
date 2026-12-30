use super::*;
use serde_json::json;

#[test]
fn every_sdk_of_a_release_is_offered() {
    let (rid, name) = here();
    let sdk = |version: &str| {
        json!({ "version": version, "files": [
            { "rid": rid, "name": "dotnet-sdk.pkg", "url": "https://x/p", "hash": "aa" },
            { "rid": rid, "name": name, "url": format!("https://x/{version}"), "hash": "bb" },
        ] })
    };
    let channel = json!({ "releases": [
        { "sdks": [sdk("10.0.405"), sdk("10.0.116")] },
        { "sdk": sdk("10.0.100") },
    ] });
    let found = sdks(&channel, true);
    let versions: Vec<_> = found.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(versions, ["10.0.405", "10.0.116", "10.0.100"]);
    assert_eq!(found[0].url, "https://x/10.0.405");
    assert_eq!(found[0].sum, Sum::Sha512("bb".into()));
}
