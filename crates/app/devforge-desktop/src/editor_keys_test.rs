use std::sync::Mutex;

use serde_json::json;

use super::*;

fn sample() -> PluginId {
    PluginId::parse("com.example.sample").expect("id")
}

fn def(id: &str, setting: Option<&str>) -> EditorKeysDef {
    EditorKeysDef {
        plugin: sample(),
        version: "1.2.0".into(),
        payload: Payload {
            id: id.into(),
            module: "ui/keys/index.js".into(),
            setting: setting.map(Into::into),
        },
    }
}

#[test]
fn keys_are_listed_while_their_setting_turns_them_on() {
    let settings =
        SettingsService::new(&PluginId::parse("com.example.platform").expect("id"), None)
            .expect("settings");
    let schema = json!({"type": "object", "properties": {
        "enabled": {"type": "boolean", "default": true},
        "other": {"type": "boolean", "default": false},
    }});
    settings
        .add_page(&sample(), "sample", "t", None, "sample", &schema)
        .expect("page");
    let keys = EditorKeys::default();
    keys.add(def("on", Some("enabled")));
    keys.add(def("off", Some("other")));
    keys.add(def("unknown", Some("missing")));
    keys.add(def("always", None));
    let listed = keys.list(&settings);
    let ids: Vec<_> = listed.iter().map(|k| k.id.as_str()).collect();
    assert_eq!(ids, ["on", "always"]);
    assert_eq!(listed[0].version, "1.2.0");
    assert_eq!(listed[0].settings["other"], json!(false));
}

#[test]
fn windows_hear_of_keys_that_come_and_go() {
    let keys = EditorKeys::default();
    let heard = Arc::new(Mutex::new(0));
    let count = Arc::clone(&heard);
    keys.on_change(move || *count.lock().expect("count") += 1);
    keys.add(def("a", None));
    keys.remove_plugin(&sample());
    keys.remove_plugin(&sample());
    assert_eq!(*heard.lock().expect("count"), 2, "nothing left to remove");
}
