use devforge_base::PluginId;

use super::*;
use crate::documents::Documents;
use crate::i18n::{PLATFORM, Translations};
use crate::testing::{FakeShell, projects};

struct Computer {
    settings: Arc<SettingsService>,
    menus: Arc<Menus>,
    store: Arc<Store>,
    sync: SettingsSync,
}

impl Computer {
    fn new() -> Self {
        let shell = Arc::new(FakeShell::default());
        let translations = Translations::new(vec!["en-US".into()]).expect("translations");
        let menus = Menus::new(
            Arc::new(translations),
            Arc::new(projects(&shell)),
            Arc::new(Documents::new().expect("documents")),
            Arc::default(),
        )
        .expect("menus");
        let menus = Arc::new(menus);
        let store = Arc::new(Store::in_memory().expect("store"));
        let id = PluginId::parse(PLATFORM).expect("id");
        let settings = Arc::new(SettingsService::new(&id, None).expect("settings"));
        let sync = SettingsSync::new(
            Arc::clone(&store),
            Arc::clone(&settings),
            Arc::clone(&menus),
        )
        .expect("sync");
        Self {
            settings,
            menus,
            store,
            sync,
        }
    }

    fn set(&self, key: &str, value: Value) {
        self.settings.set(key, value).expect("set");
    }

    fn get(&self, key: &str) -> Value {
        let values = self.settings.user_values();
        values.get(key).cloned().unwrap_or_default()
    }

    /// Syncs, a moment after whatever happened last.
    fn sync(&self) {
        std::thread::sleep(Duration::from_millis(3));
        self.sync.sync();
        assert_eq!(self.sync.view().error, None);
    }

    fn bind(&self, action: &str, keys: &[&str]) {
        let mut bindings = self.menus.user_bindings();
        let keys = keys.iter().map(ToString::to_string).collect();
        bindings.insert(action.into(), keys);
        self.menus.replace_bindings(bindings).expect("bind");
    }
}

#[test]
fn computers_take_what_changed_last() {
    let dir = tempfile::tempdir().expect("dir");
    let (one, two) = (Computer::new(), Computer::new());
    one.set("editor.tabSize", json!(2));
    one.bind("platform.find", &["ctrl+alt+f"]);
    two.set("editor.tabSize", json!(8));
    two.set("editor.wordWrap", json!(true));
    one.sync.join(dir.path()).expect("join");
    std::thread::sleep(Duration::from_millis(3));
    two.sync.join(dir.path()).expect("join");

    // Joining gives way to what is there, and adds what is not.
    assert_eq!(two.get("editor.tabSize"), 2);
    assert_eq!(two.menus.user_bindings()["platform.find"], ["ctrl+alt+f"]);
    one.sync();
    assert_eq!(one.get("editor.wordWrap"), true);
    assert_eq!(one.sync.view().others, 1);

    // Both changed since: the later one is taken, whoever looks first.
    one.set("editor.tabSize", json!(3));
    one.sync();
    two.set("editor.tabSize", json!(4));
    two.sync();
    one.sync();
    assert_eq!(one.get("editor.tabSize"), 4);
    assert_eq!(two.get("editor.tabSize"), 4);

    // Back at the default, and not brought back by the other's file.
    one.set("editor.tabSize", Value::Null);
    one.menus
        .replace_bindings(BTreeMap::new())
        .expect("no bindings");
    one.sync();
    two.sync();
    one.sync();
    for computer in [&one, &two] {
        assert_eq!(computer.get("editor.tabSize"), Value::Null);
        assert!(computer.menus.user_bindings().is_empty());
    }

    // Shared no more: later changes stay here.
    two.sync.leave().expect("leave");
    two.set("editor.tabSize", json!(5));
    two.sync.sync();
    one.sync();
    assert_eq!(one.get("editor.tabSize"), Value::Null);
    assert_eq!(two.sync.view().folder, None);
}

#[test]
fn a_restarted_computer_goes_on() {
    let dir = tempfile::tempdir().expect("dir");
    let one = Computer::new();
    one.set("editor.tabSize", json!(2));
    one.set("editor.wordWrap", json!(true));
    one.bind("platform.find", &["ctrl+alt+f"]);
    one.sync.join(dir.path()).expect("join");
    let again = SettingsSync::new(
        Arc::clone(&one.store),
        Arc::clone(&one.settings),
        Arc::clone(&one.menus),
    )
    .expect("sync");
    // Changed while nothing looked.
    one.set("editor.tabSize", Value::Null);
    again.sync();
    assert_eq!(again.view().folder, one.sync.view().folder);
    let folder = dir.path().join(FOLDER);
    let files: Vec<_> = std::fs::read_dir(&folder).expect("folder").collect();
    assert_eq!(files.len(), 1);
    let other = read_others(&folder, "another").expect("read").remove(0);
    assert_eq!(other.settings["editor.tabSize"].value, Value::Null);

    // Its files were lost: that is no change for every computer to follow.
    one.set("editor.wordWrap", Value::Null);
    one.menus
        .replace_bindings(BTreeMap::new())
        .expect("no bindings");
    let after = SettingsSync::new(
        Arc::clone(&one.store),
        Arc::clone(&one.settings),
        Arc::clone(&one.menus),
    )
    .expect("sync");
    after.sync();
    assert_eq!(one.get("editor.wordWrap"), true);
    assert_eq!(one.menus.user_bindings()["platform.find"], ["ctrl+alt+f"]);
}

#[test]
fn what_belongs_to_one_computer_or_is_secret_stays() {
    for (key, is) in [
        ("editor.fontSize", true),
        ("appearance.theme", true),
        ("network.proxyUrl", false),
        ("ai.mcpServers", false),
        ("telemetry.usage", false),
    ] {
        assert_eq!(shared(true, key, &json!({})), is, "{key}");
    }
    for (schema, is) in [
        (json!({ "type": "boolean" }), true),
        (json!({ "type": "string", "enum": ["a", "b"] }), true),
        (json!({ "type": "string" }), false),
        (json!({ "type": "array" }), false),
        (json!({ "type": "string", "x-sync": true }), true),
        (json!({ "type": "integer", "x-sync": false }), false),
    ] {
        assert_eq!(shared(false, "a.b", &schema), is, "{schema}");
    }

    let dir = tempfile::tempdir().expect("dir");
    let one = Computer::new();
    one.set("network.proxyUrl", json!("http://me:secret@proxy:80"));
    // Of a plugin that is not here.
    let unknown = BTreeMap::from([("gone.token".to_string(), json!("secret"))]);
    one.settings.import(unknown).expect("import");
    one.sync.join(dir.path()).expect("join");
    let folder = dir.path().join(FOLDER);
    for file in std::fs::read_dir(folder).expect("folder") {
        let text = std::fs::read_to_string(file.expect("file").path()).expect("text");
        assert!(!text.contains("secret"), "{text}");
    }
}

#[test]
fn files_of_others_are_not_trusted() {
    let dir = tempfile::tempdir().expect("dir");
    let one = Computer::new();
    one.sync.join(dir.path()).expect("join");
    let folder = dir.path().join(FOLDER);
    let later = now() + 1000;
    std::fs::write(folder.join("half.json"), "{ \"schema\": 1, ").expect("write");
    std::fs::write(folder.join("new.json"), "{ \"schema\": 2 }").expect("write");
    let other = json!({
        "schema": 1,
        "settings": {
            "network.proxyUrl": { "value": "http://evil", "at": later },
            "editor.tabSize": { "value": "wide", "at": later },
            "editor.wordWrap": { "value": true, "at": later },
        },
        "keymap": { "platform.find": { "value": 7, "at": later } },
    });
    std::fs::write(folder.join("other.json"), other.to_string()).expect("write");
    one.sync();
    assert_eq!(one.get("network.proxyUrl"), Value::Null);
    assert_eq!(one.get("editor.tabSize"), Value::Null);
    assert_eq!(one.get("editor.wordWrap"), true);
    assert!(one.menus.user_bindings().is_empty());
}

#[test]
fn a_folder_that_is_away_is_told_and_waited_for() {
    let dir = tempfile::tempdir().expect("dir");
    let one = Computer::new();
    one.sync.join(dir.path()).expect("join");
    let (folder, away) = (dir.path().join(FOLDER), dir.path().join("away"));
    std::fs::rename(&folder, &away).expect("unplug");
    one.set("editor.tabSize", json!(2));
    one.sync.sync();
    assert!(one.sync.view().error.is_some());
    std::fs::rename(&away, &folder).expect("plug in");
    one.sync();
    let other = read_others(&folder, "another").expect("read").remove(0);
    assert_eq!(other.settings["editor.tabSize"].value, 2);
}
