use super::*;

fn plugin(manifest: &str, code: &str) -> Vec<SourceFile> {
    let file = |path: &str, text: &str| SourceFile {
        path: path.into(),
        text: text.into(),
    };
    vec![
        file("plugins/toy/plugin.toml", manifest),
        file("plugins/toy/backend/src/lib.rs", code),
        file("plugins/other/backend/src/lib.rs", "\"missing\": 1"),
        file("plugins/toy/backend/src/lib_test.rs", "\"missing\": 1"),
    ]
}

#[test]
fn a_server_started_by_code_is_told_when_missing() {
    let own = format!("[plugin]\n\n{POINT}\nid = \"toy\"\nimpl = \"server\"\n");
    let silent = check(&plugin(&own, "json!({ \"waiting\": true })"));
    assert_eq!(silent.len(), 1);
    assert_eq!(silent[0].line, 3);
    for tells in [
        "Servers::new(ID, KEY)",
        "json!({ \"missing\": \"text\" })",
        "host.download(&asked)",
    ] {
        assert!(check(&plugin(&own, tells)).is_empty(), "{tells}");
    }
    // One in the package is always there.
    let packed = format!("{POINT}\nid = \"toy\"\ncommand = \"bin/toy\"\n\n[other]\nimpl = \"x\"\n");
    assert!(check(&plugin(&packed, "")).is_empty());
}

#[test]
fn an_sdk_is_offered_for_download() {
    let provider = |more: &str| format!("{PROVIDER}\nid = \"toy\"\nkind = \"toy\"\n{more}\n[x]\n");
    assert_eq!(check(&plugin(&provider("downloads = false"), "")).len(), 1);
    assert!(check(&plugin(&provider(""), "")).is_empty());
}
