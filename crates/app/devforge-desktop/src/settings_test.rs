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
        [
            "appearance",
            "editor",
            "templates",
            "system",
            "languages",
            "network",
            "ai",
            "telemetry",
            "updates",
            "marketplace",
            "indexes"
        ]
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
            "editor.lineNumbers",
            "editor.inlayHints",
            "editor.stickyLines",
            "editor.inlineSuggestions",
            "editor.inlineNotes",
            "editor.colors",
            "editor.overview",
            "editor.minimap",
            "editor.indentGuides",
            "editor.bracketColors",
            "editor.todoWords",
            "editor.fileTypes",
            "editor.previews",
            "editor.autoSave",
            "editor.selectOpened"
        ]
    );
    assert_eq!(editor.properties[0].value, json!(13));
    let all = service.all_pages();
    assert_eq!(all.len(), ids.len());
    assert_eq!(all[1], editor);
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

#[test]
fn a_plugin_reads_and_writes_only_its_own_settings_and_hears_of_changes() {
    let service = SettingsService::new(&platform(), None).expect("service");
    let sample = PluginId::parse("com.example.sample").expect("id");
    service
        .add_page(
            &sample,
            "sample",
            "settings.sample",
            None,
            "sample",
            &json!({"type": "object", "properties": {
                "mode": {"type": "string", "enum": ["a", "b"], "default": "a"},
                "home": {"type": "string", "default": ""}
            }}),
        )
        .expect("page");
    let service = std::sync::Arc::new(service);
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (kept, observed) = (
        std::sync::Arc::clone(&heard),
        std::sync::Arc::downgrade(&service),
    );
    service.observe_keys(move |keys| {
        if let Some(service) = observed.upgrade() {
            service.tell_owners(keys, |owner, event| {
                kept.lock()
                    .expect("lock")
                    .push((owner.to_string(), event.clone()));
            });
        }
    });

    let all = service
        .plugin_request(&sample, "settings/get", Value::Null)
        .expect("get");
    assert_eq!(all, json!({"sample.mode": "a", "sample.home": ""}));
    service
        .plugin_request(
            &sample,
            "settings/set",
            json!({"key": "sample.mode", "value": "b"}),
        )
        .expect("set");
    assert_eq!(
        service
            .plugin_request(&sample, "settings/get", json!({"keys": ["sample.mode"]}))
            .expect("get"),
        json!({"sample.mode": "b"})
    );
    service.set(THEME, json!("dark")).expect("theme");
    assert_eq!(
        *heard.lock().expect("lock"),
        [
            (
                "com.example.sample".to_string(),
                json!({"keys": ["sample.mode"]})
            ),
            (platform().to_string(), json!({"keys": [THEME]}))
        ]
    );

    for (method, params) in [
        ("settings/get", json!({"keys": [THEME]})),
        ("settings/set", json!({"key": THEME, "value": "light"})),
    ] {
        assert_eq!(
            service
                .plugin_request(&sample, method, params)
                .expect_err("not its own")
                .code(),
            "settings.not-owner"
        );
    }
    assert_eq!(
        service
            .plugin_request(
                &sample,
                "settings/set",
                json!({"key": "sample.mode", "value": "c"})
            )
            .expect_err("rejected")
            .code(),
        "settings.rejected"
    );
}

#[test]
fn a_page_in_a_group_of_another_says_so_and_every_ai_setting_has_its_group() {
    let service = SettingsService::new(&platform(), None).expect("service");
    let maker = PluginId::parse("org.example.maker").expect("id");
    let schema =
        json!({ "type": "object", "properties": { "url": { "type": "string", "default": "" } } });
    service
        .add_page(&maker, "maker", "t", Some("ai"), "maker", &schema)
        .expect("page");
    service.group_page("maker", "models");
    let pages = service.pages();
    let of = |id: &str| pages.iter().find(|page| page.id == id).expect("page");
    assert_eq!(of("maker").group.as_deref(), Some("models"));
    let groups: Vec<&str> = of("ai").groups.iter().map(|g| g.id.as_str()).collect();
    assert!(groups.contains(&"models"));
    for property in service.page("ai").expect("page").properties {
        let group = property.schema["x-group"].as_str().expect("a group");
        assert!(groups.contains(&group), "{}", property.key);
    }
}
