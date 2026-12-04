use devforge_base::{Error, PluginId};
use devforge_ext::{MessageBus, Scope};
use devforge_store::Store;
use serde_json::json;

use super::TaskHistory;
use crate::{TaskManager, TaskSpec, TaskState};

#[test]
fn archives_finished_tasks_with_logs_and_prunes() {
    let store = Store::in_memory().expect("store");
    let history = TaskHistory::new(&store).expect("history");
    let manager = TaskManager::new(MessageBus::new("app"), 2);
    let scope = Scope::root("app");

    let ok = manager
        .spawn(
            TaskSpec::new("task.build", PluginId::platform()),
            &scope,
            |ctx| {
                ctx.info("compiling 3 files");
                Ok(json!(3))
            },
        )
        .expect("spawn");
    manager.wait(ok).expect("done");
    let failed = manager
        .spawn(
            TaskSpec::new("task.download", PluginId::platform()),
            &scope,
            |_| Err(Error::new("net.timeout")),
        )
        .expect("spawn");
    manager.wait(failed).expect("done");

    assert_eq!(history.archive_finished(&manager).expect("archive"), 2);
    assert!(manager.list().is_empty());

    let entries = history.recent(10).expect("recent");
    assert_eq!(entries.len(), 2);
    let build = entries
        .iter()
        .find(|entry| entry.info.spec.title == "task.build")
        .expect("build entry");
    assert_eq!(build.info.state, TaskState::Succeeded { result: json!(3) });
    assert_eq!(build.logs[0].text, "compiling 3 files");
    assert!(entries[0].seq > entries[1].seq, "newest first");

    assert_eq!(history.prune(1).expect("prune"), 1);
    assert_eq!(history.recent(10).expect("recent").len(), 1);
}
