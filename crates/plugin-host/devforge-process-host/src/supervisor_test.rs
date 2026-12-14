use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_base::PluginId;
use serde_json::{Value, json};

use crate::fixture::echo_plugin;
use crate::{LaunchSpec, NoHost, RestartPolicy, Supervisor, SupervisorEvent};

fn spec() -> LaunchSpec {
    let program = echo_plugin().to_path_buf();
    let cwd = program.parent().expect("dir").to_path_buf();
    let mut spec = LaunchSpec::new(
        PluginId::parse("org.devlive.devforge.echo").expect("id"),
        program,
        cwd,
    );
    spec.timeout = Duration::from_secs(10);
    spec.grace = Duration::from_secs(2);
    spec
}

fn fast_policy(max_crashes: u32) -> RestartPolicy {
    RestartPolicy {
        initial_delay: Duration::from_millis(20),
        max_delay: Duration::from_millis(80),
        window: Duration::from_secs(60),
        max_crashes,
    }
}

/// Events by name, in order.
#[derive(Default, Clone)]
struct Events(Arc<Mutex<Vec<String>>>);

impl Events {
    fn listener(&self) -> impl Fn(&PluginId, &SupervisorEvent) + Send + Sync + 'static {
        let events = Arc::clone(&self.0);
        move |_plugin, event| {
            let name = match event {
                SupervisorEvent::Crashed { exit_code, .. } => format!("crashed {exit_code:?}"),
                SupervisorEvent::Restarting { attempt, .. } => format!("restarting {attempt}"),
                SupervisorEvent::Restarted { attempt } => format!("restarted {attempt}"),
                SupervisorEvent::RestartFailed { attempt, .. } => format!("failed {attempt}"),
                SupervisorEvent::GaveUp { crashes } => format!("gave up {crashes}"),
            };
            events.lock().expect("lock").push(name);
        }
    }

    fn get(&self) -> Vec<String> {
        self.0.lock().expect("lock").clone()
    }

    /// Waits until `name` has been seen `count` times.
    fn wait_for(&self, name: &str, count: usize) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.get().iter().filter(|e| *e == name).count() < count {
            assert!(Instant::now() < deadline, "no {name} in {:?}", self.get());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn crash(supervisor: &Supervisor) {
    let plugin = supervisor.plugin().expect("running");
    let _ = plugin.handle_command("crash", &Value::Null);
}

#[test]
fn restarts_a_crashed_plugin() {
    let events = Events::default();
    let supervisor = Supervisor::start(spec(), Arc::new(NoHost), fast_policy(5), events.listener())
        .expect("start");
    let first = supervisor.plugin().expect("running");
    crash(&supervisor);
    events.wait_for("restarted 1", 1);

    let second = supervisor.plugin().expect("running again");
    assert!(!Arc::ptr_eq(&first, &second));
    assert_eq!(
        second.handle_command("echo", &json!("back")).expect("echo"),
        json!("back")
    );
    assert_eq!(
        events.get(),
        ["crashed Some(3)", "restarting 1", "restarted 1"]
    );

    supervisor.stop();
    assert!(!second.is_running());
    assert_eq!(
        supervisor.plugin().expect_err("stopped").code(),
        "process.stopped"
    );
    // A requested stop is not a crash.
    assert_eq!(events.get().len(), 3);
}

#[test]
fn gives_up_after_too_many_crashes() {
    let events = Events::default();
    let supervisor = Supervisor::start(spec(), Arc::new(NoHost), fast_policy(3), events.listener())
        .expect("start");
    for n in 1..=2 {
        crash(&supervisor);
        events.wait_for(&format!("restarted {n}"), 1);
    }
    crash(&supervisor);
    events.wait_for("gave up 3", 1);
    assert_eq!(
        supervisor.plugin().expect_err("gave up").code(),
        "process.restart.exhausted"
    );
    assert_eq!(events.get().last().map(String::as_str), Some("gave up 3"));
    supervisor.stop();
    assert_eq!(
        supervisor.plugin().expect_err("still gave up").code(),
        "process.restart.exhausted"
    );
}

#[test]
fn a_failing_relaunch_counts_as_a_crash() {
    let dir = tempfile::tempdir().expect("tempdir");
    let program = dir
        .path()
        .join(format!("echo{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(echo_plugin(), &program).expect("copy");
    let mut spec = spec();
    spec.program = program.clone();

    let events = Events::default();
    let supervisor = Supervisor::start(spec, Arc::new(NoHost), fast_policy(3), events.listener())
        .expect("start");
    // The executable disappears, e.g. a broken update. Moved away, not deleted: Windows
    // deletes no program that runs, but lets it be renamed.
    std::fs::rename(&program, dir.path().join("gone")).expect("move away");
    crash(&supervisor);
    events.wait_for("gave up 3", 1);
    assert_eq!(
        events.get(),
        [
            "crashed Some(3)",
            "restarting 1",
            "failed 1",
            "restarting 2",
            "failed 2",
            "gave up 3"
        ]
    );
}

#[test]
fn stopping_during_a_restart_delay_launches_nothing() {
    let events = Events::default();
    let policy = RestartPolicy {
        initial_delay: Duration::from_secs(30),
        ..fast_policy(5)
    };
    let supervisor =
        Supervisor::start(spec(), Arc::new(NoHost), policy, events.listener()).expect("start");
    crash(&supervisor);
    events.wait_for("restarting 1", 1);
    assert_eq!(
        supervisor.plugin().expect_err("restarting").code(),
        "process.restarting"
    );
    let started = Instant::now();
    supervisor.stop();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(events.get(), ["crashed Some(3)", "restarting 1"]);
    assert_eq!(
        supervisor.plugin().expect_err("stopped").code(),
        "process.stopped"
    );
}

#[test]
fn a_failing_first_launch_is_an_error() {
    let mut spec = spec();
    spec.program = spec.cwd.join("missing");
    let error =
        Supervisor::start(spec, Arc::new(NoHost), fast_policy(5), |_, _| {}).expect_err("missing");
    assert_eq!(error.code(), "process.spawn.failed");
}
