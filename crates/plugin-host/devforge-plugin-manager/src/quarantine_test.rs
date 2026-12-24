use std::time::{Duration, Instant};

use devforge_base::Error;

use super::super::tests::{World, applied, depends_on, id, manifest, names};
use super::{CrashPolicy, FailureWindow};
use crate::{ChangeOutcome, PluginState};

const POLICY: CrashPolicy = CrashPolicy {
    window: Duration::from_secs(60),
    max_failures: 2,
};

fn crash() -> Error {
    Error::new("wasm.trap")
}

#[test]
fn the_window_forgets_old_failures() {
    let start = Instant::now();
    let mut window = FailureWindow::default();
    assert!(!window.record(start, &POLICY));
    assert!(!window.record(start + Duration::from_secs(10), &POLICY));
    assert!(window.record(start + Duration::from_secs(20), &POLICY));

    let mut window = FailureWindow::default();
    assert!(!window.record(start, &POLICY));
    assert!(!window.record(start + Duration::from_secs(30), &POLICY));
    // The first failure has left the window.
    assert!(!window.record(start + Duration::from_secs(61), &POLICY));
    assert_eq!(window.len(), 2);
}

fn world() -> World {
    let mut world = World::new();
    world.manager = world.manager.with_crash_policy(POLICY);
    world
}

#[test]
fn repeated_failures_quarantine_the_plugin_and_what_needs_it() {
    let world = world();
    world.install(manifest("maven", "1.0.0", "", ""));
    world.install(manifest("spring", "1.0.0", "", &depends_on("maven")));
    world.manager.activate(&id("maven")).expect("activate");
    world.manager.activate(&id("spring")).expect("activate");
    world.runtime.take_log();

    for _ in 0..POLICY.max_failures {
        let outcome = world
            .manager
            .report_failure(&id("maven"), crash())
            .expect("report");
        assert_eq!(outcome, None);
    }
    assert_eq!(world.state("maven"), Some(PluginState::Active));

    let outcome = world
        .manager
        .report_failure(&id("maven"), crash())
        .expect("report")
        .expect("quarantined");
    let (cascade, failed) = applied(&outcome);
    assert_eq!(cascade, &names(&["spring"]));
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(world.state("maven"), Some(PluginState::Quarantined));
    assert_eq!(world.state("spring"), Some(PluginState::ResolveFailed));
    assert!(world.manager.running_ids().is_empty());
    assert_eq!(
        world.runtime.take_log(),
        ["deactivate spring@1.0.0", "deactivate maven@1.0.0"]
    );

    let record = world.manager.plugins().get(&id("maven")).expect("record");
    let problem = record.problem.expect("problem");
    assert_eq!(problem.code(), "plugin.quarantine.repeated-failures");
    assert_eq!(problem.cause().map(Error::code), Some("wasm.trap"));
    assert!(world.manager.activate(&id("maven")).is_err());
}

#[test]
fn contributors_to_its_points_are_restarted() {
    let world = world();
    world.install(manifest(
        "maven",
        "1.0.0",
        "",
        "[[extension-points]]\nname = \"importContributor\"\ndynamic = true\ndeclarative = true",
    ));
    world.install(manifest(
        "lombok",
        "1.0.0",
        "",
        "[[extensions.\"org.devlive.devforge.maven.importContributor\"]]\nid = \"lombok\"",
    ));
    world.manager.activate(&id("maven")).expect("activate");
    world.manager.activate(&id("lombok")).expect("activate");
    world.runtime.take_log();

    let outcome = world
        .manager
        .quarantine(&id("maven"), crash())
        .expect("quarantine");
    let (cascade, failed) = applied(&outcome);
    assert_eq!(*cascade, names(&["lombok"]));
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(world.state("maven"), Some(PluginState::Quarantined));
    assert_eq!(world.state("lombok"), Some(PluginState::Active));
    assert_eq!(
        world.runtime.take_log(),
        [
            "deactivate lombok@1.0.0",
            "deactivate maven@1.0.0",
            "activate lombok@1.0.0"
        ]
    );
}

#[test]
fn restore_lets_the_plugin_and_its_dependents_run_again() {
    let world = world();
    world.install(manifest("maven", "1.0.0", "", ""));
    world.install(manifest("spring", "1.0.0", "", &depends_on("maven")));
    world.manager.activate(&id("maven")).expect("activate");
    world
        .manager
        .quarantine(&id("maven"), crash())
        .expect("quarantine");
    // Quarantining again changes nothing.
    applied(
        &world
            .manager
            .quarantine(&id("maven"), crash())
            .expect("again"),
    );

    let errors = world.manager.restore(&id("maven")).expect("restore");
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(world.state("maven"), Some(PluginState::Resolved));
    assert_eq!(world.state("spring"), Some(PluginState::Resolved));
    world.manager.activate(&id("maven")).expect("activate");
    // The failure count started over.
    for _ in 0..POLICY.max_failures {
        assert_eq!(
            world
                .manager
                .report_failure(&id("maven"), crash())
                .expect("report"),
            None
        );
    }
    let error = world
        .manager
        .restore(&id("maven"))
        .expect_err("not quarantined");
    assert_eq!(error.code(), "plugin.state.invalid-transition");
}

#[test]
fn a_leak_while_quarantining_ends_pending_restart() {
    let world = world();
    world.install(manifest("maven", "1.0.0", "", ""));
    world
        .runtime
        .script
        .lock()
        .expect("lock")
        .leak
        .insert("maven@1.0.0".into());
    world.manager.activate(&id("maven")).expect("activate");

    let outcome = world
        .manager
        .quarantine(&id("maven"), crash())
        .expect("quarantine");
    let ChangeOutcome::PendingRestart { problems } = outcome else {
        panic!("{outcome:?}");
    };
    let codes: Vec<&str> = problems.iter().map(Error::code).collect();
    assert_eq!(codes, ["plugin.unload.leak", "wasm.trap"]);
    assert_eq!(world.state("maven"), Some(PluginState::PendingRestart));
}

#[test]
fn a_call_that_is_about_to_return_is_no_leak() {
    let world = world();
    world.install(manifest("maven", "1.0.0", "", ""));
    world.manager.activate(&id("maven")).expect("activate");
    let called = world.manager.instance(&id("maven")).expect("running");
    let call = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));
        drop(called);
    });

    let outcome = world
        .manager
        .quarantine(&id("maven"), crash())
        .expect("quarantine");
    applied(&outcome);
    assert_eq!(world.state("maven"), Some(PluginState::Quarantined));
    call.join().expect("the call");
}

#[test]
fn unknown_plugins_are_reported() {
    let world = world();
    let error = world
        .manager
        .quarantine(&id("missing"), crash())
        .expect_err("missing");
    assert_eq!(error.code(), "plugin.not-found");
}

#[test]
fn the_relay_reports_off_the_callers_thread() {
    use std::sync::Arc;

    use super::FailureRelay;

    let relay = FailureRelay::new();
    // Before the manager is connected, reports are only logged.
    relay.report(&id("maven"), crash(), true);

    let world = world();
    world.install(manifest("maven", "1.0.0", "", ""));
    world.install(manifest("gradle", "1.0.0", "", ""));
    let manager = Arc::new(world.manager);
    relay.connect(&manager);

    relay.report(&id("maven"), crash(), true);
    for _ in 0..=POLICY.max_failures {
        relay.report(&id("gradle"), crash(), false);
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let quarantined =
        |name: &str| manager.plugins().state(&id(name)) == Some(PluginState::Quarantined);
    while !(quarantined("maven") && quarantined("gradle")) {
        assert!(Instant::now() < deadline, "failures were not handled");
        std::thread::sleep(Duration::from_millis(10));
    }
}
