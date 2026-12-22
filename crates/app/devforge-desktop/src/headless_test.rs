use super::*;

#[test]
fn a_window_asks_the_core_and_everything_stays_in_one_folder() {
    let home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let (host, problems) =
        Headless::start(home.path(), &[], &json!({ "appearance.language": "en" })).expect("start");
    assert!(problems.is_empty());
    let window = host
        .window("project-1", project.path(), |_, _| {})
        .expect("window");
    let values = window
        .request("settings/get", json!({ "keys": ["appearance.language"] }))
        .expect("settings");
    assert!(values.to_string().contains("en"), "{values}");
    assert!(home.path().join("app.db").is_file());
    assert_eq!(
        window
            .plugin("com.example.none", "x", Value::Null)
            .expect_err("no such plugin")
            .code()
            .split('.')
            .next(),
        Some("plugin")
    );
}
