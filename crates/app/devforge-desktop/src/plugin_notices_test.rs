use std::sync::Arc;
use std::time::Duration;

use devforge_base::PluginId;
use devforge_protocol::{Endpoint, Frame, Message, decode, in_proc_pair};
use serde_json::{Value, json};

use super::{CHANGED, Notices, Tone};
use crate::sessions::Windows;

fn plugin() -> PluginId {
    PluginId::parse("org.example.tools").expect("id")
}

fn fixture() -> (Arc<Notices>, Endpoint) {
    let windows: Arc<Windows> = Arc::default();
    let (page, core) = in_proc_pair();
    windows.register("w1", core);
    (Arc::new(Notices::new(windows)), page)
}

fn changes(page: &Endpoint) -> usize {
    let mut count = 0;
    while let Ok(Some(Frame::Text(text))) = page.recv_frame(Some(Duration::from_millis(50))) {
        if let Message::Notification { method, .. } = decode(&text).expect("decode") {
            assert_eq!(method, CHANGED);
            count += 1;
        }
    }
    count
}

fn notice(id: &str, message: &str) -> Value {
    json!({
        "window": "w1",
        "id": id,
        "tone": "warning",
        "message": message,
        "params": { "version": "21" },
        "actions": [
            { "id": "download", "label": "notice.download", "primary": true },
            { "id": "choose", "label": "notice.choose", "settings": "toolchains" },
        ],
    })
}

#[test]
fn a_notice_is_shown_replaced_and_cleared() {
    let (notices, page) = fixture();
    assert!(notices.plugin_notification(&plugin(), "ui/notice", notice("jdk", "notice.missing")));
    assert!(notices.plugin_notification(&plugin(), "ui/notice", notice("jdk", "notice.other")));
    let shown = notices.list("w1");
    assert_eq!(shown.len(), 1, "the same id replaces it");
    assert_eq!(shown[0].message, "notice.other");
    assert_eq!(shown[0].tone, Tone::Warning);
    assert_eq!(shown[0].params["version"], "21");
    assert_eq!(shown[0].actions[1].settings.as_deref(), Some("toolchains"));
    assert!(notices.list("w2").is_empty());

    assert!(notices.plugin_notification(
        &plugin(),
        "ui/clearNotice",
        json!({ "window": "w1", "id": "jdk" })
    ));
    assert!(notices.list("w1").is_empty());
    assert_eq!(changes(&page), 3);
    assert!(!notices.plugin_notification(&plugin(), "ui/emit", Value::Null));
}

#[test]
fn pressing_a_button_takes_the_notice_away() {
    let (notices, _page) = fixture();
    notices.plugin_notification(&plugin(), "ui/notice", notice("jdk", "notice.missing"));
    assert!(notices.act("w1", &plugin(), "jdk", "unknown").is_err());
    notices
        .act("w1", &plugin(), "jdk", "download")
        .expect("act");
    assert!(notices.list("w1").is_empty());
    assert!(notices.act("w1", &plugin(), "jdk", "download").is_err());

    notices.plugin_notification(&plugin(), "ui/notice", notice("jdk", "notice.missing"));
    notices.dismiss("w1", &plugin(), "jdk");
    assert!(notices.list("w1").is_empty());
}

#[test]
fn malformed_or_crowded_notices_are_dropped() {
    let (notices, _page) = fixture();
    let mut crowded = notice("jdk", "notice.missing");
    crowded["actions"] = json!([
        { "id": "a", "label": "a" }, { "id": "b", "label": "b" },
        { "id": "c", "label": "c" }, { "id": "d", "label": "d" },
    ]);
    notices.plugin_notification(&plugin(), "ui/notice", crowded);
    notices.plugin_notification(&plugin(), "ui/notice", json!({ "id": "x" }));
    assert!(notices.list("w1").is_empty());
}

#[test]
fn a_stopped_plugin_takes_its_notices_and_a_closed_window_forgets_them() {
    let (notices, _page) = fixture();
    notices.plugin_notification(&plugin(), "ui/notice", notice("jdk", "notice.missing"));
    notices.retain_plugins(&[plugin()]);
    assert_eq!(notices.list("w1").len(), 1);
    notices.retain_plugins(&[]);
    assert!(notices.list("w1").is_empty());
    notices.plugin_notification(&plugin(), "ui/notice", notice("jdk", "notice.missing"));
    notices.window_closed("w1");
    assert!(notices.list("w1").is_empty());
}

#[test]
fn a_notice_without_a_window_shows_in_every_window_until_one_takes_it_away() {
    let (notices, page) = fixture();
    let mut everywhere = notice("runtime", "notice.runtime");
    everywhere.as_object_mut().expect("object").remove("window");
    assert!(notices.plugin_notification(&plugin(), "ui/notice", everywhere));
    assert!(notices.plugin_notification(&plugin(), "ui/notice", notice("jdk", "notice.missing")));
    assert_eq!(changes(&page), 2);
    let ids =
        |window: &str| -> Vec<String> { notices.list(window).into_iter().map(|n| n.id).collect() };
    assert_eq!(ids("w1"), ["runtime", "jdk"]);
    assert_eq!(ids("w2"), ["runtime"], "a window opened later sees it too");

    notices.window_closed("w2");
    notices
        .act("w2", &plugin(), "runtime", "download")
        .expect("pressed in another window");
    assert_eq!(ids("w1"), ["jdk"]);
    assert_eq!(changes(&page), 1);

    let mut again = notice("runtime", "notice.runtime");
    again.as_object_mut().expect("object").remove("window");
    notices.plugin_notification(&plugin(), "ui/notice", again);
    notices.dismiss("w1", &plugin(), "runtime");
    assert_eq!(ids("w1"), ["jdk"]);
    notices.plugin_notification(
        &plugin(),
        "ui/notice",
        json!({"id": "x", "message": "notice.x"}),
    );
    notices.plugin_notification(&plugin(), "ui/clearNotice", json!({"id": "x"}));
    assert_eq!(ids("w1"), ["jdk"]);
}
