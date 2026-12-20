use std::collections::HashMap;

use devforge_base::PluginId;
use devforge_ext::Scope;
use serde_json::{Value, json};

use super::CommandRegistry;

fn java() -> PluginId {
    PluginId::parse("org.devlive.devforge.java").expect("valid")
}

#[test]
fn executes_enabled_commands_with_arguments() {
    let registry = CommandRegistry::new();
    let scope = Scope::root("java");
    registry
        .register(
            "java.organizeImports",
            &java(),
            &scope,
            Some("editorLangId == 'java' && !readonly"),
            |_, args| Ok(json!({ "removed": args["unused"].as_array().map_or(0, Vec::len) })),
        )
        .expect("register");

    let mut context: HashMap<String, Value> =
        HashMap::from([("editorLangId".into(), json!("java"))]);
    assert!(registry.is_enabled("java.organizeImports", &context));
    let result = registry
        .execute(
            "java.organizeImports",
            &context,
            json!({ "unused": ["a", "b"] }),
        )
        .expect("run");
    assert_eq!(result, json!({ "removed": 2 }));

    context.insert("readonly".into(), json!(true));
    assert_eq!(
        registry
            .execute("java.organizeImports", &context, Value::Null)
            .expect_err("disabled")
            .code(),
        "command.disabled"
    );
}

#[test]
fn rejects_duplicates_and_bad_enablement_and_unregisters_with_scope() {
    let registry = CommandRegistry::new();
    let scope = Scope::root("java");
    registry
        .register("a", &java(), &scope, None, |_, _| Ok(Value::Null))
        .expect("register");
    assert_eq!(
        registry
            .register("a", &java(), &scope, None, |_, _| Ok(Value::Null))
            .expect_err("dup")
            .code(),
        "command.duplicate"
    );
    assert_eq!(
        registry
            .register("b", &java(), &scope, Some("x &&"), |_, _| Ok(Value::Null))
            .expect_err("bad when")
            .code(),
        "when.parse.unexpected-end"
    );
    scope.dispose();
    let context: HashMap<String, Value> = HashMap::new();
    assert_eq!(
        registry
            .execute("a", &context, Value::Null)
            .expect_err("gone")
            .code(),
        "command.not-found"
    );
}

#[test]
fn contains_handler_panics() {
    let registry = CommandRegistry::new();
    let scope = Scope::root("java");
    registry
        .register("boom", &java(), &scope, None, |_, _| panic!("bug"))
        .expect("register");
    let context: HashMap<String, Value> = HashMap::new();
    assert_eq!(
        registry
            .execute("boom", &context, Value::Null)
            .expect_err("panic")
            .code(),
        "command.panicked"
    );
}

#[test]
fn tells_the_observer_of_commands_that_run() {
    let registry = CommandRegistry::new();
    let scope = Scope::root("java");
    registry
        .register("java.build", &java(), &scope, Some("ready"), |_, _| {
            Ok(Value::Null)
        })
        .expect("register");
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = std::sync::Arc::clone(&seen);
    registry.observe(std::sync::Arc::new(move |id: &str, plugin: &PluginId| {
        record.lock().expect("lock").push(format!("{id} {plugin}"));
    }));
    let ready: HashMap<String, Value> = HashMap::from([("ready".into(), json!(true))]);
    registry
        .execute("java.build", &ready, Value::Null)
        .expect("run");
    let _ = registry.execute("java.build", &HashMap::new(), Value::Null);
    let _ = registry.execute("java.missing", &ready, Value::Null);
    assert_eq!(
        *seen.lock().expect("lock"),
        ["java.build org.devlive.devforge.java"],
        "only commands that run"
    );
}
