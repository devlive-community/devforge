use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use devforge_base::PluginId;
use devforge_tasks::TaskInfo;
use serde_json::{Value, json};

use super::{Key, ServerWorks};
use crate::tasks::Tasks;

fn key() -> Key {
    let plugin = PluginId::parse("com.example.sample").expect("id");
    ("/work/demo".into(), plugin, "fake".into())
}

fn progress(value: Value) -> Value {
    json!({ "token": "t", "value": value })
}

fn until(what: &str, mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn state(task: &TaskInfo) -> String {
    serde_json::to_value(task).expect("json")["state"].to_string()
}

fn works() -> (Arc<ServerWorks>, Arc<Tasks>) {
    let tasks = Arc::new(Tasks::new());
    let works = Arc::new(ServerWorks::default());
    works.set_tasks(Arc::downgrade(&tasks));
    (works, tasks)
}

#[test]
fn work_that_lasts_is_a_task_with_the_servers_words() {
    let (works, tasks) = works();
    let told = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&told);
    works.set_changed(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    works.message(&key(), &json!({ "type": 3, "message": "with the wrapper" }));
    works.progress(
        &key(),
        "Toy",
        &progress(json!({ "kind": "begin", "title": "Importing" })),
    );
    assert!(tasks.list().is_empty(), "not at once");
    until("the task", || !tasks.list().is_empty());
    assert!(works.busy(&key()));
    works.progress(
        &key(),
        "Toy",
        &progress(json!({ "kind": "report", "message": "50%", "percentage": 50 })),
    );
    works.progress(&key(), "Toy", &progress(json!({ "kind": "end" })));
    until("its end", || !works.busy(&key()));
    let task = tasks.wait(tasks.list()[0].id).expect("task");
    assert!(state(&task).contains("succeeded"), "{}", state(&task));
    assert_eq!(task.spec.project.as_deref(), Some(Path::new("/work/demo")));
    let lines: Vec<String> = tasks.logs(task.id, 0).into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["with the wrapper", "Importing"]);
    assert_eq!(told.load(Ordering::SeqCst), 2);
}

#[test]
fn short_work_is_not_shown_unless_it_failed() {
    let (works, tasks) = works();
    works.progress(
        &key(),
        "Toy",
        &progress(json!({ "kind": "begin", "title": "a" })),
    );
    works.progress(&key(), "Toy", &progress(json!({ "kind": "end" })));
    std::thread::sleep(super::MOMENT + Duration::from_millis(300));
    assert!(tasks.list().is_empty());

    works.progress(
        &key(),
        "Toy",
        &progress(json!({ "kind": "begin", "title": "a" })),
    );
    works.message(&key(), &json!({ "type": 1, "message": "no such module" }));
    works.progress(&key(), "Toy", &progress(json!({ "kind": "end" })));
    until("the failed task", || !tasks.list().is_empty());
    let task = tasks.wait(tasks.list()[0].id).expect("task");
    assert!(state(&task).contains("failed"), "{}", state(&task));
    assert!(works.failed(&key()));
    // Done after all.
    works.progress(
        &key(),
        "Toy",
        &progress(json!({ "kind": "begin", "title": "a" })),
    );
    works.progress(&key(), "Toy", &progress(json!({ "kind": "end" })));
    until("it is forgotten", || !works.failed(&key()));
}

#[test]
fn work_ends_with_its_server() {
    let (works, tasks) = works();
    works.progress(
        &key(),
        "Toy",
        &progress(json!({ "kind": "begin", "title": "a" })),
    );
    until("the task", || !tasks.list().is_empty());
    works.gone(&key());
    let task = tasks.wait(tasks.list()[0].id).expect("task");
    assert!(state(&task).contains("cancelled"), "{}", state(&task));
}
