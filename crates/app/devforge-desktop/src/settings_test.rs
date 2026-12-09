use std::time::Duration;

use devforge_base::PluginId;
use devforge_protocol::{Frame, Message, decode, in_proc_pair};
use devforge_settings::Layer;
use serde_json::{Value, json};

use super::{CHANGED, SettingsService, THEME};

fn platform() -> PluginId {
    PluginId::parse("org.devlive.devforge.platform").expect("id")
}

#[test]
fn platform_pages_list_their_settings_in_order() {
    let service = SettingsService::new(&platform(), None).expect("service");
    let ids: Vec<String> = service.pages().into_iter().map(|p| p.id).collect();
    assert_eq!(
        ids,
        ["appearance", "editor", "system", "languages", "network"]
    );
    let editor = service.page("editor").expect("editor");
    let keys: Vec<&str> = editor.properties.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "editor.fontSize",
            "editor.tabSize",
            "editor.insertSpaces",
            "editor.wordWrap",
            "editor.lineNumbers"
        ]
    );
    assert_eq!(editor.properties[0].value, json!(13));
    assert_eq!(editor.properties[0].source, Layer::Default);
    assert_eq!(
        service.page("nope").expect_err("unknown").code(),
        "settings.page.unknown"
    );
}

#[test]
fn user_values_are_checked_saved_and_announced() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("devforge/settings.json");
    let service = SettingsService::new(&platform(), Some(file.clone())).expect("service");
    let (page, core) = in_proc_pair();
    service.listen(core);

    service.set("editor.fontSize", json!(15)).expect("set");
    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("file")).expect("json");
    assert_eq!(saved, json!({"editor.fontSize": 15}));
    let frame = page
        .recv_frame(Some(Duration::from_secs(5)))
        .expect("receive")
        .expect("frame");
    let Frame::Text(text) = frame else {
        panic!("text")
    };
    let Message::Notification { method, params } = decode(&text).expect("decode") else {
        panic!("notification")
    };
    assert_eq!(method, CHANGED);
    assert_eq!(params, json!({"keys": ["editor.fontSize"]}));

    let rejected = service
        .set("editor.fontSize", json!(400))
        .expect_err("too big");
    assert_eq!(rejected.code(), "settings.rejected");
    assert_eq!(
        service
            .set("nope.key", json!(1))
            .expect_err("unknown")
            .code(),
        "settings.unknown-key"
    );

    service.set("editor.fontSize", Value::Null).expect("reset");
    assert_eq!(
        service.values(&["editor.fontSize".into()])["editor.fontSize"],
        json!(13)
    );

    // A new start reads what was saved.
    service.set(THEME, json!("dark")).expect("theme");
    let again = SettingsService::new(&platform(), Some(file)).expect("again");
    assert_eq!(again.values(&[THEME.into()])[THEME], json!("dark"));
}

#[test]
fn a_damaged_file_or_stale_value_does_not_stop_the_start() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("settings.json");
    std::fs::write(&file, "{ not json").expect("write");
    SettingsService::new(&platform(), Some(file.clone())).expect("damaged file");

    std::fs::write(&file, r#"{"editor.tabSize": 99, "gone.plugin": true}"#).expect("write");
    let service = SettingsService::new(&platform(), Some(file)).expect("stale value");
    let editor = service.page("editor").expect("editor");
    let tab = editor
        .properties
        .iter()
        .find(|p| p.key == "editor.tabSize")
        .expect("tab");
    assert!(tab.invalid);
    assert_eq!(
        tab.value,
        json!(4),
        "an invalid value falls back to the default"
    );
}

#[test]
fn plugins_add_pages_under_others() {
    let service = SettingsService::new(&platform(), None).expect("service");
    let maven = PluginId::parse("org.devlive.devforge.maven").expect("id");
    service
        .add_page(
            &maven,
            "maven",
            "settings.maven",
            Some("build-tools"),
            "maven",
            &json!({"type": "object", "properties": {"offline": {"type": "boolean", "default": false}}}),
        )
        .expect("page");
    let page = service.page("maven").expect("maven");
    assert_eq!(page.info.parent.as_deref(), Some("build-tools"));
    assert_eq!(page.properties[0].key, "maven.offline");
    let duplicate = service
        .add_page(
            &maven,
            "maven2",
            "t",
            None,
            "maven",
            &json!({"type": "object", "properties": {"offline": {"type": "boolean"}}}),
        )
        .expect_err("same keys");
    assert_eq!(duplicate.code(), "settings.key.duplicate");
}

#[test]
fn a_removed_plugin_can_declare_its_settings_again() {
    let service = SettingsService::new(&platform(), None).expect("service");
    let maven = PluginId::parse("org.devlive.devforge.maven").expect("id");
    let schema =
        json!({"type": "object", "properties": {"offline": {"type": "boolean", "default": false}}});
    service
        .add_page(&maven, "maven", "t", None, "maven", &schema)
        .expect("first");
    service.remove_plugin(&maven);
    assert!(
        service.values(&["maven.offline".into()]).is_empty(),
        "undeclared"
    );
    service
        .add_page(&maven, "maven", "t", None, "maven", &schema)
        .expect("again");
    assert_eq!(
        service.values(&["maven.offline".into()])["maven.offline"],
        json!(false)
    );
}
