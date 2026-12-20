use std::collections::BTreeMap;
use std::sync::Arc;

use devforge_base::PluginId;
use devforge_plugin_manager::DisabledList;
use devforge_plugin_manifest::Manifest;
use devforge_store::Store;
use serde_json::json;

use super::{Onboarding, Steps, step_def};
use crate::documents::Documents;
use crate::i18n::{PLATFORM, Translations};
use crate::menus::Menus;
use crate::plugins::tests::{catalog, fixture};
use crate::settings::SettingsService;
use crate::testing::{FakeShell, projects};

const MEMBERS: &str = r#"{ id = "org.example.html", version = "^1" }"#;

struct Parts {
    store: Arc<Store>,
    settings: Arc<SettingsService>,
    menus: Arc<Menus>,
    steps: Arc<Steps>,
}

fn parts() -> Parts {
    let shell = Arc::new(FakeShell::default());
    let translations = Arc::new(Translations::new(vec!["en-US".into()]).expect("translations"));
    let menus = Menus::new(
        translations,
        Arc::new(projects(&shell)),
        Arc::new(Documents::new().expect("documents")),
        Arc::default(),
    )
    .expect("menus");
    Parts {
        store: Arc::new(Store::in_memory().expect("store")),
        settings: Arc::new(
            SettingsService::new(&PluginId::parse(PLATFORM).expect("id"), None).expect("settings"),
        ),
        menus: Arc::new(menus),
        steps: Arc::default(),
    }
}

fn onboarding(parts: &Parts, plugins: &Arc<crate::plugins::Plugins>) -> Onboarding {
    Onboarding::new(
        PluginId::parse(PLATFORM).expect("id"),
        Arc::clone(&parts.store),
        Arc::clone(plugins),
        Arc::clone(&parts.settings),
        Arc::clone(&parts.menus),
        Arc::clone(&parts.steps),
    )
    .expect("onboarding")
}

fn manifest() -> Manifest {
    Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.java"
name = "java.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest")
}

#[test]
fn the_wizard_shows_in_one_window_until_finished() {
    let f = fixture("en-US");
    assert!(f.load(&DisabledList::default()).is_empty());
    let parts = self::parts();
    let onboarding = onboarding(&parts, &f.plugins);
    let first = onboarding.state();
    assert!(first.wizard);
    assert!(!first.offer_stacks, "the catalog has no packs");
    assert!(
        !onboarding.state().wizard,
        "a second window does not show it"
    );

    onboarding.finish().expect("finish");
    onboarding.finish().expect("finish twice");
    let again = self::onboarding(&parts, &f.plugins);
    assert!(!again.pending(), "kept in the store");
    assert!(!again.state().wizard);
}

#[test]
fn the_stacks_are_offered_only_when_the_catalog_has_packs() {
    let f = fixture("en-US");
    assert!(f.load(&DisabledList::default()).is_empty());
    catalog(&f, MEMBERS);
    let parts = self::parts();
    let onboarding = onboarding(&parts, &f.plugins);
    assert!(onboarding.should_offer());
    assert!(onboarding.state().offer_stacks);
    onboarding.finish().expect("finish");
    assert!(!onboarding.should_offer());
}

#[test]
fn steps_are_ordered_and_show_the_settings_that_exist() {
    let f = fixture("en-US");
    assert!(f.load(&DisabledList::default()).is_empty());
    let parts = self::parts();
    let onboarding = onboarding(&parts, &f.plugins);
    let manifest = manifest();
    parts.steps.add(
        step_def(
            &manifest,
            &json!({
                "id": "style",
                "title": "onboarding.style",
                "settings": ["editor.tabSize", "nobody.declares"],
                "order": 20
            }),
        )
        .expect("step"),
    );
    parts.steps.add(
        step_def(
            &manifest,
            &json!({ "id": "empty", "title": "onboarding.empty", "settings": ["nobody.declares"] }),
        )
        .expect("step"),
    );
    let steps = onboarding.steps();
    let ids: Vec<&str> = steps.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "org.devlive.devforge.platform.appearance",
            "com.example.java.style"
        ],
        "a step with no setting that exists is left out"
    );
    let style: Vec<&str> = steps[1]
        .properties
        .iter()
        .map(|p| p.property.key.as_str())
        .collect();
    assert_eq!(style, ["editor.tabSize"]);
    assert_eq!(steps[1].properties[0].plugin.as_str(), PLATFORM);

    parts
        .steps
        .remove_plugin(&PluginId::parse("com.example.java").expect("id"));
    assert_eq!(onboarding.steps().len(), 1);
}

#[test]
fn steps_must_name_settings_and_leave_the_first_orders_to_the_platform() {
    let manifest = manifest();
    for payload in [
        json!({ "id": "a", "title": "t", "settings": [] }),
        json!({ "id": "a b", "title": "t", "settings": ["editor.tabSize"] }),
        json!({ "id": "a", "title": "t", "settings": ["editor.tabSize"], "order": 3 }),
        json!({ "id": "a", "title": "t", "settings": ["editor.tabSize"], "other": 1 }),
    ] {
        let error = step_def(&manifest, &payload).expect_err("invalid");
        assert_eq!(error.code(), "plugin.extension.invalid", "{payload}");
    }
}

#[test]
fn settings_and_the_keymap_round_trip_through_a_file() {
    let f = fixture("en-US");
    assert!(f.load(&DisabledList::default()).is_empty());
    let parts = self::parts();
    let onboarding = onboarding(&parts, &f.plugins);
    parts
        .settings
        .set("editor.tabSize", json!(2))
        .expect("tab size");
    parts
        .menus
        .replace_bindings(BTreeMap::from([(
            "platform.find".to_string(),
            vec!["ctrl+alt+f".to_string()],
        )]))
        .expect("bindings");
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("exported.json");
    onboarding.export_to(&file).expect("export");

    let other = self::parts();
    let target = self::onboarding(&other, &f.plugins);
    let imported = target.import_from(&file).expect("import");
    assert_eq!(imported.settings, 1);
    assert_eq!(imported.bindings, 1);
    assert!(imported.refused.is_empty());
    assert_eq!(
        other.settings.values(&["editor.tabSize".to_string()])["editor.tabSize"],
        json!(2)
    );
    assert_eq!(other.menus.user_bindings()["platform.find"], ["ctrl+alt+f"]);
}

#[test]
fn an_import_keeps_what_fits_and_refuses_the_rest() {
    let f = fixture("en-US");
    assert!(f.load(&DisabledList::default()).is_empty());
    let parts = self::parts();
    let onboarding = onboarding(&parts, &f.plugins);
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("in.json");
    std::fs::write(
        &file,
        json!({
            "schema": 1,
            "settings": { "editor.tabSize": "wide", "editor.fontSize": 15 }
        })
        .to_string(),
    )
    .expect("write");
    let imported = onboarding.import_from(&file).expect("import");
    assert_eq!(imported.settings, 1);
    assert_eq!(imported.refused, ["editor.tabSize"]);
    assert_eq!(imported.bindings, 0);

    std::fs::write(&file, r#"{ "schema": 9 }"#).expect("write");
    let error = onboarding.import_from(&file).expect_err("schema");
    assert_eq!(error.code(), "settings.import.invalid");
    std::fs::write(&file, "not json").expect("write");
    assert!(onboarding.import_from(&file).is_err());
}
