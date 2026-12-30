use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_base::PluginId;
use devforge_protocol::{Endpoint, Frame, Message, decode, in_proc_pair};
use devforge_tasks::{TaskId, TaskInfo, TaskSpec, TaskState};
use serde_json::{Value, json};

use super::{CHANGED, LOG, Tasks};
use crate::projects::Shell;
use crate::sessions::lock;
use crate::testing::FakeShell;

fn plugin() -> PluginId {
    PluginId::parse("org.example.builder").expect("id")
}

/// The task the plugin started last, once it is in `state`.
fn wait_for(tasks: &Tasks, done: impl Fn(&TaskInfo) -> bool) -> TaskInfo {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(task) = tasks.list().into_iter().find(|task| done(task)) {
            return task;
        }
        assert!(
            Instant::now() < deadline,
            "no such task: {:?}",
            tasks.list()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn notifications(page: &devforge_protocol::Endpoint) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    while let Ok(Some(Frame::Text(text))) = page.recv_frame(Some(Duration::from_millis(200))) {
        if let Message::Notification { method, params } = decode(&text).expect("decode") {
            out.push((method, params));
        }
    }
    out
}

#[test]
fn platform_tasks_reach_the_pages() {
    let tasks = Tasks::new();
    let (page, core) = in_proc_pair();
    tasks.listen("main", Arc::new(FakeShell::default()), core);
    let id = tasks
        .spawn(
            TaskSpec::new("task.index", PluginId::platform()),
            |context| {
                context.progress(Some(0.5), Some("task.step.scan"));
                context.info("12 files");
                Ok(json!(12))
            },
        )
        .expect("spawn");
    let done = tasks.wait(id).expect("done");
    assert!(matches!(done.state, TaskState::Succeeded { .. }));
    let seen = notifications(&page);
    assert!(
        seen.iter()
            .any(|(method, params)| method == LOG && params["line"]["text"] == "12 files")
    );
    assert!(seen.iter().any(
        |(method, params)| method == CHANGED && params["task"]["state"]["state"] == "succeeded"
    ));
    let lines = tasks.logs(id, 0);
    assert_eq!(lines.len(), 2, "its step is told too: {lines:?}");
    assert_eq!(lines[0].text, "task.step.scan");
    assert!(lines[0].message.is_some());
    assert_eq!(done.last.expect("last").text, "12 files");

    tasks.clear(None);
    assert!(tasks.list().is_empty());
}

#[test]
fn a_plugin_runs_reports_and_ends_its_task() {
    let tasks = Tasks::new();
    let me = plugin();
    assert!(tasks.plugin_notification(
        &me,
        "task/start",
        json!({ "key": "build", "title": "task.build", "params": { "module": "app" } })
    ));
    let running = wait_for(&tasks, |task| task.state == TaskState::Running);
    assert_eq!(running.spec.plugin, me);
    assert_eq!(running.spec.params["module"], "app");
    // The same key cannot run twice; the second start is refused, not a second task.
    tasks.plugin_notification(
        &me,
        "task/start",
        json!({ "key": "build", "title": "task.build" }),
    );
    tasks.plugin_notification(
        &me,
        "task/progress",
        json!({ "key": "build", "fraction": 0.25, "step": "task.compile" }),
    );
    tasks.plugin_notification(
        &me,
        "task/log",
        json!({ "key": "build", "level": "warn", "text": "deprecated API" }),
    );
    // A text of another plugin that works for it.
    tasks.plugin_notification(
        &me,
        "task/log",
        json!({ "key": "build", "message": true, "text": "waiting.choice",
                "plugin": "org.example.bridge", "params": { "version": 25 } }),
    );
    tasks.say(&me, "build", "tasks.line.asking", &[("name", "jq".into())]);
    let progressed = wait_for(&tasks, |task| task.log_count == 4);
    assert_eq!(progressed.progress, Some(0.25));
    assert_eq!(progressed.step.as_deref(), Some("task.compile"));
    tasks.plugin_notification(&me, "task/end", json!({ "key": "build", "error": null }));
    let done = wait_for(&tasks, |task| task.state.is_finished());
    assert!(matches!(done.state, TaskState::Succeeded { .. }));
    assert_eq!(tasks.list().len(), 1);
    let lines = tasks.logs(done.id, 0);
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    let expected = [
        "task.compile",
        "deprecated API",
        "waiting.choice",
        "tasks.line.asking",
    ];
    assert_eq!(texts, expected);
    assert!(lines[1].message.is_none());
    let message = lines[2].message.clone().expect("message");
    assert_eq!(
        message.plugin.expect("plugin").as_str(),
        "org.example.bridge"
    );
    assert_eq!(message.params["version"], 25);
    let message = lines[3].message.clone().expect("message");
    assert_eq!(message.plugin, Some(PluginId::platform()));

    // A failure carries the plugin's error.
    tasks.plugin_notification(
        &me,
        "task/start",
        json!({ "key": "build", "title": "task.build" }),
    );
    wait_for(&tasks, |task| task.state == TaskState::Running);
    tasks.plugin_notification(
        &me,
        "task/end",
        json!({ "key": "build", "error": { "code": "build.failed", "params": { "errors": 3 } } }),
    );
    let failed = wait_for(&tasks, |task| {
        matches!(task.state, TaskState::Failed { .. })
    });
    let TaskState::Failed { error } = failed.state else {
        unreachable!()
    };
    assert_eq!(error.code(), "build.failed");

    assert!(!tasks.plugin_notification(&me, "ui/emit", json!({})));
}

#[test]
fn cancelling_tells_the_plugin_and_a_stopped_plugin_fails_its_tasks() {
    let tasks = Tasks::new();
    let told: Arc<Mutex<Vec<(PluginId, String)>>> = Arc::default();
    let sink = Arc::clone(&told);
    tasks.set_cancel_hook(move |plugin, key| {
        sink.lock()
            .expect("told")
            .push((plugin.clone(), key.to_string()))
    });
    let me = plugin();

    // As the SDK sends it: no parameters is null.
    tasks.plugin_notification(
        &me,
        "task/start",
        json!({ "key": "download", "title": "task.download", "params": null, "cancellable": true }),
    );
    let running = wait_for(&tasks, |task| task.state == TaskState::Running);
    tasks.cancel(running.id).expect("cancel");
    let cancelled = wait_for(&tasks, |task| task.state == TaskState::Cancelled);
    assert_eq!(cancelled.id, running.id);
    assert_eq!(
        *told.lock().expect("told"),
        [(me.clone(), "download".to_string())]
    );

    tasks.plugin_notification(
        &me,
        "task/start",
        json!({ "key": "sync", "title": "task.sync", "cancellable": false }),
    );
    let running = wait_for(&tasks, |task| task.state == TaskState::Running);
    assert_eq!(
        tasks
            .cancel(running.id)
            .expect_err("not cancellable")
            .code(),
        "task.not-cancellable"
    );
    tasks.retain_plugins(&[PluginId::platform()]);
    let failed = wait_for(&tasks, |task| {
        task.id == running.id && task.state.is_finished()
    });
    let TaskState::Failed { error } = failed.state else {
        panic!("{:?}", failed.state)
    };
    assert_eq!(error.code(), "task.plugin-stopped");
    assert_eq!(
        tasks.cancel(TaskId(999)).expect_err("unknown").code(),
        "task.not-found"
    );
}

#[test]
fn a_failed_retryable_task_is_started_again_by_its_plugin() {
    let tasks = Tasks::new();
    let me = plugin();
    let retried = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = std::sync::Arc::clone(&retried);
    tasks.set_retry_hook(move |plugin, key| {
        seen.lock()
            .expect("seen")
            .push((plugin.clone(), key.to_string()));
    });
    let fail = |key: &str, retryable: bool| {
        tasks.plugin_notification(
            &me,
            "task/start",
            json!({ "key": key, "title": "task.prepare", "retryable": retryable }),
        );
        wait_for(&tasks, |task| task.state == TaskState::Running);
        tasks.plugin_notification(
            &me,
            "task/end",
            json!({ "key": key, "error": { "code": "download.network" } }),
        );
        wait_for(&tasks, |task| {
            matches!(task.state, TaskState::Failed { .. }) && task.spec.retryable == retryable
        })
    };
    let plain = fail("plain", false);
    assert_eq!(
        tasks.retry(plain.id).expect_err("plain").code(),
        "task.not-retryable"
    );
    let failed = fail("prepare", true);
    tasks.retry(failed.id).expect("retry");
    assert_eq!(
        *retried.lock().expect("retried"),
        [(me.clone(), "prepare".to_string())]
    );
    assert!(
        tasks.list().iter().all(|task| task.id != failed.id),
        "it left the list"
    );
    assert_eq!(
        tasks.retry(failed.id).expect_err("gone").code(),
        "task.not-retryable"
    );
}

#[test]
fn a_task_forgotten_while_it_runs_leaves_the_list_once_it_finishes() {
    let tasks = Tasks::new();
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let spec = TaskSpec::new("index.task", plugin());
    let id = tasks
        .spawn(spec, move |_context| {
            let _ = wait.recv();
            Ok(Value::Null)
        })
        .expect("spawn");
    wait_for(&tasks, |task| {
        task.id == id && task.state == TaskState::Running
    });

    tasks.forget(id);
    assert!(
        tasks.list().iter().any(|task| task.id == id),
        "still running"
    );
    release.send(()).expect("release");
    let deadline = Instant::now() + Duration::from_secs(5);
    while tasks.list().iter().any(|task| task.id == id) {
        assert!(Instant::now() < deadline, "never left: {:?}", tasks.list());
        std::thread::sleep(Duration::from_millis(10));
    }

    // A task never started is not remembered.
    tasks.forget(TaskId(9_999));
}

#[test]
fn a_project_task_is_only_told_to_the_windows_of_that_project() {
    let shell = Arc::new(FakeShell::default());
    for (window, root) in [("one", "/p/one"), ("two", "/p/two")] {
        lock(&shell.projects).insert(window.into(), root.into());
    }
    let tasks = Tasks::new();
    let (one, first) = in_proc_pair();
    let (two, second) = in_proc_pair();
    tasks.listen("one", Arc::clone(&shell) as Arc<dyn Shell>, first);
    tasks.listen("two", shell, second);
    let spec = |title: &str| TaskSpec::new(title, PluginId::platform());
    let of_one = spec("task.one").of(Path::new("/p/one"));
    for spec in [of_one, spec("task.all")] {
        let id = tasks.spawn(spec, |_| Ok(json!(1))).expect("spawn");
        tasks.wait(id).expect("done");
    }
    let titles = |page: &Endpoint| {
        let mut titles: Vec<String> = notifications(page)
            .iter()
            .filter_map(|(_, params)| params["task"]["spec"]["title"].as_str())
            .map(String::from)
            .collect();
        titles.sort();
        titles.dedup();
        titles
    };
    assert_eq!(titles(&one), ["task.all", "task.one"]);
    assert_eq!(titles(&two), ["task.all"]);
    assert_eq!(tasks.list_of(Some(Path::new("/p/one"))).len(), 2);
    assert_eq!(tasks.list_of(Some(Path::new("/p/two"))).len(), 1);
    tasks.clear(Some(Path::new("/p/two")));
    let left = tasks.list();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].spec.title, "task.one");
}
