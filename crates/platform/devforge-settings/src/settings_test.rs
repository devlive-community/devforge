use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use devforge_base::PluginId;
use devforge_ext::{MessageBus, Scope};
use serde_json::{Value, json};

use super::{Layer, SETTINGS_CHANGED, Settings};

fn editor_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "tabSize": { "type": "integer", "minimum": 1, "maximum": 16, "default": 4 },
            "formatOnSave": { "type": "boolean", "default": false }
        }
    })
}

type Changes = Arc<Mutex<Vec<Vec<String>>>>;

fn setup() -> (Arc<Settings>, Arc<Scope>, Changes) {
    let bus = MessageBus::new("app");
    let scope = Scope::root("app");
    let changes = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&changes);
    bus.subscribe(&SETTINGS_CHANGED, &scope, move |event| {
        sink.lock().expect("lock").push(event.keys.clone());
    })
    .expect("subscribe");
    let settings = Settings::new(bus);
    settings
        .declare(&PluginId::platform(), &scope, "editor", &editor_schema())
        .expect("declare");
    (settings, scope, changes)
}

#[test]
fn resolves_layers_by_priority() {
    let (settings, _scope, changes) = setup();
    assert_eq!(settings.get("editor.tabSize"), Some(json!(4)));
    settings
        .set(Layer::User, "editor.tabSize", Some(json!(2)))
        .expect("user");
    settings
        .set(Layer::Project, "editor.tabSize", Some(json!(8)))
        .expect("project");
    assert_eq!(settings.get_as::<u32>("editor.tabSize").expect("typed"), 8);

    settings
        .set(Layer::Project, "editor.tabSize", None)
        .expect("reset");
    let inspection = settings.inspect("editor.tabSize").expect("declared");
    assert_eq!(inspection.effective, json!(2));
    assert_eq!(inspection.source, Layer::User);

    let changes = changes.lock().expect("lock");
    assert!(
        changes.len() >= 4,
        "declare + three effective changes: {changes:?}"
    );
    assert!(
        changes
            .iter()
            .skip(1)
            .all(|keys| keys == &["editor.tabSize"])
    );
}

#[test]
fn rejects_invalid_and_unknown_writes() {
    let (settings, _scope, _) = setup();
    let error = settings
        .set(Layer::User, "editor.tabSize", Some(json!(99)))
        .expect_err("too big");
    assert_eq!(error.code(), "settings.rejected");
    assert_eq!(
        error.cause().expect("cause").code(),
        "settings.invalid-value"
    );
    assert_eq!(
        settings
            .set(Layer::User, "editor.nope", Some(json!(1)))
            .expect_err("unknown")
            .code(),
        "settings.unknown-key"
    );
    assert_eq!(
        settings
            .set(Layer::Default, "editor.tabSize", Some(json!(1)))
            .expect_err("ro")
            .code(),
        "settings.layer.read-only"
    );
}

#[test]
fn policy_locks_keys() {
    let (settings, _scope, _) = setup();
    settings
        .set(Layer::Policy, "editor.formatOnSave", Some(json!(true)))
        .expect("policy");
    assert_eq!(
        settings
            .set(Layer::User, "editor.formatOnSave", Some(json!(false)))
            .expect_err("locked")
            .code(),
        "settings.locked"
    );
    assert!(
        settings
            .inspect("editor.formatOnSave")
            .expect("declared")
            .locked
    );
    assert_eq!(settings.get("editor.formatOnSave"), Some(json!(true)));
}

#[test]
fn loaded_invalid_values_are_reported_and_skipped() {
    let (settings, _scope, _) = setup();
    let invalid = settings
        .load_layer(
            Layer::User,
            BTreeMap::from([
                ("editor.tabSize".to_string(), json!("wide")),
                ("maven.offline".to_string(), json!(true)),
            ]),
        )
        .expect("load");
    assert_eq!(invalid, ["editor.tabSize"]);
    assert_eq!(
        settings.get("editor.tabSize"),
        Some(json!(4)),
        "falls back to default"
    );
    let inspection = settings.inspect("editor.tabSize").expect("declared");
    assert_eq!(inspection.invalid, [Layer::User]);
    assert_eq!(
        settings.export_layer(Layer::User).get("maven.offline"),
        Some(&json!(true)),
        "values for plugins not loaded yet are kept"
    );
}

#[test]
fn declarations_follow_the_plugin_scope() {
    let (settings, scope, _) = setup();
    let maven = scope.child("maven");
    let owner = PluginId::parse("org.devlive.devforge.maven").expect("valid");
    let schema = json!({ "properties": { "offline": { "type": "boolean", "default": false } } });
    settings
        .declare(&owner, &maven, "maven", &schema)
        .expect("declare");
    assert_eq!(
        settings
            .declare(&owner, &maven, "maven", &schema)
            .expect_err("dup")
            .code(),
        "settings.key.duplicate"
    );
    maven.dispose();
    assert_eq!(settings.get("maven.offline"), None);

    let bad = json!({ "properties": { "x": { "type": "integer", "default": "one" } } });
    assert_eq!(
        settings
            .declare(&owner, &scope, "bad", &bad)
            .expect_err("default")
            .code(),
        "settings.schema.invalid-default"
    );
}
