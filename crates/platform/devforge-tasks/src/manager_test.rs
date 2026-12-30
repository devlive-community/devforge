use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use devforge_base::{Error, PluginId};
use devforge_ext::{MessageBus, Scope};
use serde_json::json;

use super::{LogLevel, TASK_EVENTS, TaskEvent, TaskManager, TaskSpec, TaskState};

fn spec(title: &str) -> TaskSpec {
    TaskSpec::new(title, PluginId::platform())
}

#[test]
fn runs_work_with_progress_logs_and_events() {
    let bus = MessageBus::new("app");
    let scope = Scope::root("app");
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    bus.subscribe(&TASK_EVENTS, &scope, move |event| {
        sink.lock().expect("lock").push(event.clone());
    })
    .expect("subscribe");
    let manager = TaskManager::new(Arc::clone(&bus), 2);

    let id = manager
        .spawn(
            spec("task.import-project").param("name", "shop"),
            &scope,
            |ctx| {
                ctx.progress(Some(0.5), Some("task.step.resolve"));
                ctx.info("resolved 12 dependencies");
                ctx.log(LogLevel::Warn, "missing sources for slf4j");
                Ok(json!({ "modules": 3 }))
            },
        )
        .expect("spawn");
    let info = manager.wait(id).expect("finished");
    assert_eq!(
        info.state,
        TaskState::Succeeded {
            result: json!({ "modules": 3 })
        }
    );
    assert_eq!(info.progress, Some(1.0));
    assert_eq!(info.step.as_deref(), Some("task.step.resolve"));
    let lines = manager.logs(id, 0);
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    let expected = [
        "task.step.resolve",
        "resolved 12 dependencies",
        "missing sources for slf4j",
    ];
    assert_eq!(texts, expected, "each step is told too");
    assert!(lines[0].message.is_some() && lines[1].message.is_none());
    assert_eq!(manager.logs(id, 1).len(), 2);
    assert_eq!(info.last, lines.last().cloned());

    let events = events.lock().expect("lock");
    let states: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            TaskEvent::Changed { task } => Some(task.state.clone()),
            TaskEvent::Log { .. } => None,
        })
        .collect();
    assert_eq!(states.first(), Some(&TaskState::Queued));
    assert!(states.contains(&TaskState::Running));
    assert!(events.iter().any(|e| matches!(e, TaskEvent::Log { .. })));
}

#[test]
fn cancels_cooperatively_and_on_scope_disposal() {
    let manager = TaskManager::new(MessageBus::new("app"), 4);
    let scope = Scope::root("app");
    let (started_tx, started_rx) = mpsc::channel();
    let id = manager
        .spawn(spec("task.index"), &scope, move |ctx| {
            started_tx.send(()).expect("signal");
            loop {
                ctx.check_cancelled()?;
                std::thread::sleep(Duration::from_millis(5));
            }
        })
        .expect("spawn");
    started_rx.recv().expect("started");
    manager.cancel(id).expect("cancel");
    assert_eq!(manager.wait(id).expect("done").state, TaskState::Cancelled);

    let project = scope.child("project");
    let (started_tx, started_rx) = mpsc::channel();
    let id = manager
        .spawn(spec("task.index"), &project, move |ctx| {
            started_tx.send(()).expect("signal");
            while !ctx.token().is_cancelled() {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(Error::cancelled())
        })
        .expect("spawn");
    started_rx.recv().expect("started");
    project.dispose();
    assert_eq!(manager.wait(id).expect("done").state, TaskState::Cancelled);
    assert_eq!(
        manager
            .spawn(spec("late"), &project, |_| Ok(json!(null)))
            .expect_err("disposed")
            .code(),
        "task.scope.disposed"
    );
}

#[test]
fn reports_failures_and_panics() {
    let manager = TaskManager::new(MessageBus::new("app"), 1);
    let scope = Scope::root("app");
    let failed = manager
        .spawn(spec("a"), &scope, |_| {
            Err(Error::new("jdk.download.checksum-mismatch"))
        })
        .expect("spawn");
    let panicked = manager
        .spawn(spec("b"), &scope, |_| panic!("bug"))
        .expect("spawn");
    match manager.wait(failed).expect("done").state {
        TaskState::Failed { error } => assert_eq!(error.code(), "jdk.download.checksum-mismatch"),
        other => panic!("unexpected {other:?}"),
    }
    match manager.wait(panicked).expect("done").state {
        TaskState::Failed { error } => assert_eq!(error.code(), "task.panicked"),
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(manager.take_finished().len(), 2);
    assert!(manager.list().is_empty());
}

#[test]
fn limits_parallelism_and_respects_non_cancellable_tasks() {
    let manager = TaskManager::new(MessageBus::new("app"), 1);
    let scope = Scope::root("app");
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (started_tx, started_rx) = mpsc::channel();
    let mut blocking = spec("first");
    blocking.cancellable = false;
    let first = manager
        .spawn(blocking, &scope, move |_| {
            started_tx.send(()).expect("signal");
            release_rx.recv().expect("release");
            Ok(json!(1))
        })
        .expect("spawn");
    started_rx.recv().expect("started");
    let second = manager
        .spawn(spec("second"), &scope, |_| Ok(json!(2)))
        .expect("spawn");
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(manager.info(second).expect("info").state, TaskState::Queued);
    assert_eq!(
        manager.cancel(first).expect_err("pinned").code(),
        "task.not-cancellable"
    );

    release_tx.send(()).expect("release");
    assert!(matches!(
        manager.wait(second).expect("done").state,
        TaskState::Succeeded { .. }
    ));
}

#[test]
fn queued_tasks_end_when_their_scope_is_disposed() {
    let manager = TaskManager::new(MessageBus::new("app"), 1);
    let app = Scope::root("app");
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (started_tx, started_rx) = mpsc::channel();
    let busy = manager
        .spawn(spec("busy"), &app, move |_| {
            started_tx.send(()).expect("signal");
            release_rx.recv().expect("release");
            Ok(json!(null))
        })
        .expect("spawn");
    started_rx.recv().expect("started");

    let project = app.child("project");
    let queued = manager
        .spawn(spec("queued"), &project, |_| Ok(json!(null)))
        .expect("spawn");
    project.dispose();
    assert_eq!(
        manager.wait(queued).expect("done").state,
        TaskState::Cancelled
    );
    release_tx.send(()).expect("release");
    manager.wait(busy).expect("done");
}

#[test]
fn prunes_the_oldest_finished_tasks() {
    let bus = MessageBus::new("app");
    let scope = Scope::root("app");
    let manager = TaskManager::new(bus, 2);
    let ids: Vec<_> = (0..4)
        .map(|n| {
            let id = manager
                .spawn(spec("task.n"), &scope, move |_| Ok(json!(n)))
                .expect("spawn");
            manager.wait(id).expect("finished");
            // Finishing times differ, so "oldest" is well defined.
            std::thread::sleep(Duration::from_millis(3));
            id
        })
        .collect();
    let (release, gate) = mpsc::channel::<()>();
    let running = manager
        .spawn(spec("task.running"), &scope, move |_| {
            let _ = gate.recv();
            Ok(json!(null))
        })
        .expect("spawn");

    let pruned: Vec<_> = manager
        .prune_finished(2)
        .into_iter()
        .map(|(info, _)| info.id)
        .collect();
    assert_eq!(pruned, [ids[1], ids[0]]);
    let mut left: Vec<_> = manager.list().into_iter().map(|info| info.id).collect();
    left.sort();
    assert_eq!(left, [ids[2], ids[3], running]);
    release.send(()).expect("release");
    manager.wait(running).expect("finished");
}
