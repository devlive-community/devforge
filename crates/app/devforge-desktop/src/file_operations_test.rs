use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use devforge_base::{Error, PluginId};
use serde_json::{Value, json};

use super::{FileOperations, operation_def};

#[test]
fn every_plugin_is_told_before_files_go_also_after_one_that_fails() {
    let plugin = |name: &str| PluginId::parse(name).expect("id");
    let operations = FileOperations::default();
    // Without a way to call plugins nothing happens.
    operations.deleting(&[PathBuf::from("/p/a")]);
    for name in ["com.example.one", "com.example.two"] {
        operations.add(
            operation_def(&plugin(name), &json!({ "id": "keep", "impl": "keep" })).expect("def"),
        );
    }
    let calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let heard = Arc::clone(&calls);
    operations.set_caller(move |plugin, implementation, method, args| {
        let mut calls = heard.lock().expect("calls");
        calls.push(format!(
            "{plugin} {implementation} {method} {}",
            args["paths"][0].as_str().unwrap_or_default()
        ));
        if calls.len() == 1 {
            return Err(Error::new("plugin.not-running"));
        }
        Ok(Value::Null)
    });
    operations.deleting(&[PathBuf::from("/p/a")]);
    operations.remove_plugin(&plugin("com.example.one"));
    operations.deleting(&[PathBuf::from("/p/b")]);
    assert_eq!(
        *calls.lock().expect("calls"),
        [
            "com.example.one keep deleting /p/a",
            "com.example.two keep deleting /p/a",
            "com.example.two keep deleting /p/b",
        ]
    );
    assert!(operation_def(&plugin("com.example.one"), &json!({ "id": "x" })).is_err());
}
