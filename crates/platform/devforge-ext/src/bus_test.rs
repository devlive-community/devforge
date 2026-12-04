use std::sync::{Arc, Mutex};

use super::{MessageBus, PublishReport, Topic};
use crate::Scope;

#[derive(Debug, Clone, PartialEq)]
struct FileSaved {
    path: String,
}

const FILE_SAVED: Topic<FileSaved> = Topic::new("platform.fileSaved");
const SAME_NAME_OTHER_TYPE: Topic<u32> = Topic::new("platform.fileSaved");

fn collect(bus: &Arc<MessageBus>, scope: &Scope, tag: &'static str, log: &Arc<Mutex<Vec<String>>>) {
    let log = Arc::clone(log);
    bus.subscribe(&FILE_SAVED, scope, move |event| {
        log.lock()
            .expect("lock")
            .push(format!("{tag}:{}", event.path));
    })
    .expect("subscribe");
}

#[test]
fn delivers_in_order_and_stops_after_scope_disposal() {
    let bus = MessageBus::new("app");
    let log = Arc::new(Mutex::new(Vec::new()));
    let first = Scope::root("first");
    let second = Scope::root("second");
    collect(&bus, &first, "a", &log);
    collect(&bus, &second, "b", &log);

    let report = bus
        .publish(
            &FILE_SAVED,
            &FileSaved {
                path: "A.java".into(),
            },
        )
        .expect("publish");
    assert_eq!(
        report,
        PublishReport {
            delivered: 2,
            failed: 0
        }
    );

    first.dispose();
    bus.publish(
        &FILE_SAVED,
        &FileSaved {
            path: "B.java".into(),
        },
    )
    .expect("publish");
    assert_eq!(
        *log.lock().expect("lock"),
        ["a:A.java", "b:A.java", "b:B.java"]
    );
    assert_eq!(bus.subscriber_count(&FILE_SAVED), 1);
}

#[test]
fn isolates_panicking_handlers() {
    let bus = MessageBus::new("app");
    let scope = Scope::root("plugins");
    let log = Arc::new(Mutex::new(Vec::new()));
    bus.subscribe(&FILE_SAVED, &scope, |_| panic!("broken plugin"))
        .expect("subscribe");
    collect(&bus, &scope, "ok", &log);
    let report = bus
        .publish(&FILE_SAVED, &FileSaved { path: "x".into() })
        .expect("publish");
    assert_eq!(
        report,
        PublishReport {
            delivered: 1,
            failed: 1
        }
    );
    assert_eq!(log.lock().expect("lock").len(), 1);
}

#[test]
fn broadcasts_downwards_only() {
    let app = MessageBus::new("app");
    let project = app.child("project");
    let scope = Scope::root("s");
    let log = Arc::new(Mutex::new(Vec::new()));
    collect(&app, &scope, "app", &log);
    collect(&project, &scope, "project", &log);

    app.publish(&FILE_SAVED, &FileSaved { path: "1".into() })
        .expect("publish");
    project
        .publish(&FILE_SAVED, &FileSaved { path: "2".into() })
        .expect("publish");
    assert_eq!(
        *log.lock().expect("lock"),
        ["app:1", "project:1", "project:2"]
    );

    drop(project);
    let report = app
        .publish(&FILE_SAVED, &FileSaved { path: "3".into() })
        .expect("publish");
    assert_eq!(report.delivered, 1);
}

#[test]
fn handlers_can_publish_reentrantly() {
    const ECHO: Topic<u32> = Topic::new("test.echo");
    let bus = MessageBus::new("app");
    let scope = Scope::root("s");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let inner_bus = Arc::clone(&bus);
    bus.subscribe(&ECHO, &scope, move |n: &u32| {
        sink.lock().expect("lock").push(*n);
        if *n > 0 {
            inner_bus.publish(&ECHO, &(n - 1)).expect("nested publish");
        }
    })
    .expect("subscribe");
    bus.publish(&ECHO, &2).expect("publish");
    assert_eq!(*seen.lock().expect("lock"), [2, 1, 0]);
}

#[test]
fn rejects_a_topic_name_reused_with_another_type() {
    let bus = MessageBus::new("app");
    let scope = Scope::root("s");
    bus.subscribe(&FILE_SAVED, &scope, |_| {})
        .expect("subscribe");
    let error = bus
        .subscribe(&SAME_NAME_OTHER_TYPE, &scope, |_| {})
        .expect_err("mismatch");
    assert_eq!(error.code(), "bus.topic.type-mismatch");
    assert_eq!(
        bus.publish(&SAME_NAME_OTHER_TYPE, &1)
            .expect_err("mismatch")
            .code(),
        "bus.topic.type-mismatch"
    );
    scope.dispose();
    assert_eq!(
        bus.subscribe(&FILE_SAVED, &scope, |_| {})
            .expect_err("disposed")
            .code(),
        "bus.scope.disposed"
    );
}
