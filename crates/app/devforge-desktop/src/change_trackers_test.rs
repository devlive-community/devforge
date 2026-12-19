use std::sync::Mutex;

use devforge_base::PluginId;
use serde_json::json;

use super::*;

fn sample() -> PluginId {
    PluginId::parse("com.example.sample").expect("id")
}

fn def(id: &str, staging: bool) -> TrackerDef {
    tracker_def(
        &sample(),
        &json!({"id": id, "title": "tracker.sample", "impl": id, "staging": staging}),
    )
    .expect("def")
}

#[test]
fn contributions_are_read_and_qualified() {
    let tracker = tracker_def(
        &sample(),
        &json!({"id": "index", "title": "t", "impl": "changes"}),
    )
    .expect("def");
    assert_eq!(tracker.id, "com.example.sample.index");
    assert!(!tracker.staging);
    assert_eq!(
        tracker_def(&sample(), &json!({"id": "x", "impl": "a"}))
            .expect_err("no title")
            .code(),
        "plugin.contribution.invalid"
    );
}

#[test]
fn the_first_tracker_tracking_the_file_gives_its_base() {
    let trackers = ChangeTrackers::default();
    trackers.add(def("none", false));
    trackers.add(def("index", true));
    trackers.set_caller(|_, implementation, method, args| {
        assert_eq!(method, BASE);
        Ok(match implementation {
            "none" => json!({"text": null}),
            _ => json!({"text": format!("was {}", args["path"].as_str().unwrap_or_default())}),
        })
    });
    let base = trackers
        .base_of(Path::new("/p/a.txt"))
        .expect("base")
        .expect("tracked");
    assert_eq!(base.tracker, "com.example.sample.index");
    assert!(base.text.starts_with("was "));
    assert!(base.staging);

    trackers.remove_plugin(&sample());
    assert_eq!(trackers.base_of(Path::new("/p/a.txt")).expect("base"), None);
}

#[test]
fn staging_goes_to_trackers_that_stage() {
    let trackers = ChangeTrackers::default();
    trackers.add(def("index", true));
    trackers.add(def("plain", false));
    let staged = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&staged);
    trackers.set_caller(move |_, implementation, method, args| {
        seen.lock().expect("lock").push((
            implementation.to_string(),
            method.to_string(),
            args["text"].clone(),
        ));
        Ok(Value::Null)
    });
    trackers
        .stage_at(Path::new("/p/a.txt"), "com.example.sample.index", "new\n")
        .expect("stage");
    assert_eq!(
        *staged.lock().expect("lock"),
        [("index".to_string(), STAGE.to_string(), json!("new\n"))]
    );
    assert_eq!(
        trackers
            .stage_at(Path::new("/p/a.txt"), "com.example.sample.plain", "x")
            .expect_err("does not stage")
            .code(),
        "changes.unknown"
    );
}

#[test]
fn a_bad_answer_is_an_error() {
    let trackers = ChangeTrackers::default();
    trackers.add(def("index", false));
    trackers.set_caller(|_, _, _, _| Ok(json!({"text": 3})));
    assert_eq!(
        trackers
            .base_of(Path::new("/p/a.txt"))
            .expect_err("bad")
            .code(),
        "changes.answer-invalid"
    );
}
