use super::*;

#[test]
fn a_program_is_chosen_itself_or_by_a_folder_it_is_in() {
    let dir = tempfile::tempdir().expect("a folder");
    let put = |path: &str| {
        let ending = if cfg!(windows) { ".exe" } else { "" };
        let path = dir.path().join(format!("{path}{ending}"));
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("made");
        std::fs::write(&path, "").expect("written");
        path
    };
    let plain = put("plain/tool");
    let installed = put("sdk/bin/tool");
    let bundled = put("Tool.app/Contents/bin/tool");
    let at = |path: &str| chosen(&dir.path().join(path), &["other", "tool"]);
    assert_eq!(chosen(&plain, &["other"]), Some(plain.clone()));
    assert_eq!(at("plain"), Some(plain.clone()));
    assert_eq!(at("sdk"), Some(installed.clone()));
    assert_eq!(at("Tool.app"), Some(bundled));
    assert_eq!(at("gone"), None);
    assert_eq!(chosen(&dir.path().join("sdk"), &["other"]), None);
    let folders = || ["plain", "sdk/bin", "plain"].map(|f| dir.path().join(f));
    assert_eq!(within(&["tool"], folders()), [plain, installed]);
}

#[test]
fn a_setting_is_seen_from_the_project() {
    let at = |value: &str| asked(&json!({ "value": value, "project": "/work" }));
    assert_eq!(at(" "), None);
    assert_eq!(at("tools/go"), Some(Path::new("/work").join("tools/go")));
    assert_eq!(
        detected(&["/bin/go".into()], None),
        json!({ "choices": [{ "value": "/bin/go" }], "uses": null })
    );
}
