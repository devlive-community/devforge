use std::sync::{Arc, Mutex};

use super::Scope;

type Log = Arc<Mutex<Vec<String>>>;
type Action = Box<dyn FnOnce() + Send>;

fn recorder() -> (Log, impl Fn(&str) -> Action) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&log);
    let make = move |name: &str| -> Action {
        let sink = Arc::clone(&sink);
        let name = name.to_string();
        Box::new(move || sink.lock().expect("lock").push(name))
    };
    (log, make)
}

#[test]
fn disposes_children_first_then_actions_in_reverse() {
    let (log, make) = recorder();
    let app = Scope::root("app");
    let plugin = app.child("maven");
    let project = plugin.child("project-1");
    app.on_dispose("app-a", make("app-a"));
    plugin.on_dispose("plugin-a", make("plugin-a"));
    plugin.on_dispose("plugin-b", make("plugin-b"));
    project.on_dispose("project-a", make("project-a"));

    assert!(app.dispose().is_clean());
    assert_eq!(
        *log.lock().expect("lock"),
        ["project-a", "plugin-b", "plugin-a", "app-a"]
    );
    assert!(project.is_disposed() && project.token().is_cancelled());
    assert!(app.dispose().is_clean(), "idempotent");
    assert_eq!(log.lock().expect("lock").len(), 4);
}

#[test]
fn a_panicking_action_does_not_stop_the_rest() {
    let (log, make) = recorder();
    let scope = Scope::root("plugin");
    scope.on_dispose("first", make("first"));
    scope.on_dispose("broken", || panic!("boom"));
    scope.on_dispose("last", make("last"));

    let report = scope.dispose();
    assert_eq!(report.failures, ["plugin: broken"]);
    assert_eq!(*log.lock().expect("lock"), ["last", "first"]);
}

#[test]
fn late_registrations_run_immediately() {
    let (log, make) = recorder();
    let scope = Scope::root("plugin");
    scope.dispose();
    assert!(!scope.on_dispose("late", make("late")));
    assert_eq!(*log.lock().expect("lock"), ["late"]);
    assert!(scope.child("late-child").is_disposed());
}

#[test]
fn reports_objects_that_outlive_their_scope() {
    let scope = Scope::root("plugin");
    let freed = Arc::new(String::from("service"));
    let leaked = Arc::new(String::from("cache"));
    scope.track("service", &freed);
    scope.track("cache", &leaked);
    let held_elsewhere = Arc::clone(&leaked);
    let owned = Mutex::new(Some(freed));
    let owned = Arc::new(owned);
    let releaser = Arc::clone(&owned);
    scope.on_dispose("drop service", move || {
        releaser.lock().expect("lock").take();
    });
    drop(leaked);

    let report = scope.dispose();
    assert_eq!(report.leaks, ["plugin: cache"]);
    drop(held_elsewhere);
}
