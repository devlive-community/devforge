use std::path::PathBuf;

use devforge_base::{Error, PluginId};
use serde_json::{Value, json};

use super::{Background, BackgroundDef};

fn plugin() -> PluginId {
    PluginId::parse("com.example.runner").expect("id")
}

fn background() -> Background {
    let background = Background::default();
    background.set_caller(|_, implementation, method, args, _| {
        assert_eq!(implementation, "runner");
        match method {
            "tasks" => Ok(json!({ "available": true, "tasks": [{ "id": 1 }] })),
            "start" => Ok(json!({ "task": { "text": args["text"] } })),
            _ => Err(Error::new("runner.task-running")),
        }
    });
    background
}

fn offer(background: &Background) {
    background.add(BackgroundDef {
        plugin: plugin(),
        implementation: "runner".into(),
    });
}

#[test]
fn there_are_no_tasks_until_a_plugin_offers_them() {
    let background = background();
    let root = PathBuf::from("/project");
    assert_eq!(background.tasks(&root).expect("none"), Value::Null);
    let refused = background.call("start", &json!({})).expect_err("no one");
    assert_eq!(refused.code(), "ai.background-unavailable");

    offer(&background);
    let answer = background.tasks(&root).expect("tasks");
    assert_eq!(answer["plugin"], json!(plugin()));
    assert_eq!(answer["tasks"][0]["id"], 1);

    background.remove_plugin(&plugin());
    assert_eq!(background.tasks(&root).expect("none"), Value::Null);
}

#[test]
fn a_failure_names_the_plugin_whose_words_tell_it() {
    let background = background();
    offer(&background);
    let error = background.call("apply", &json!({})).expect_err("running");
    assert_eq!(error.code(), "runner.task-running");
    assert_eq!(error.param("plugin"), Some(&plugin().as_str().into()));
}
