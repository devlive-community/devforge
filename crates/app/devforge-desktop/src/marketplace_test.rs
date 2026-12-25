use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use devforge_base::{Error, PluginId};
use devforge_plugin_manager::{DisabledList, PackageBuilder, PluginState};
use devforge_plugin_manifest::Manifest;
use devforge_plugin_repository::{RepositoryEditor, RepositoryKeys, Texts};
use devforge_plugin_sign::KeyPair;
use serde_json::json;

use super::Marketplace;
use crate::downloads::Downloads;
use crate::plugins::tests::fixture;
use crate::settings::SettingsService;

const NOTES: &str = "org.example.notes";
const DAY: u64 = 86_400_000;

fn keys() -> RepositoryKeys {
    RepositoryKeys {
        root: vec![KeyPair::from_seed(&[1; 32])],
        timestamp: KeyPair::from_seed(&[2; 32]),
        snapshot: KeyPair::from_seed(&[3; 32]),
        targets: KeyPair::from_seed(&[4; 32]),
    }
}

fn manifest(id: &str, version: &str, platform: &str) -> String {
    format!(
        "schema = 1\n[plugin]\nid = \"{id}\"\nname = \"plugin.name\"\nversion = \"{version}\"\n[compatibility]\nplatform = \"{platform}\"\n"
    )
}

/// Adds a package of plugin `id` to the repository.
fn add(editor: &mut RepositoryEditor, id: &str, version: &str, platform: &str, name: &str) {
    let text = manifest(id, version, platform);
    let mut builder = PackageBuilder::new();
    builder
        .file("plugin.toml", text.clone().into_bytes())
        .expect("manifest");
    builder
        .file("locales/en.json", br#"{"plugin.name": "Plugin"}"#.to_vec())
        .expect("texts");
    let mut bytes = Vec::new();
    builder
        .write(std::io::Cursor::new(&mut bytes))
        .expect("package");
    let texts: Texts = [(
        "en".to_string(),
        [
            ("name".to_string(), name.to_string()),
            ("description".to_string(), format!("{name} for everyone")),
        ]
        .into(),
    )]
    .into();
    editor
        .add_package(
            &format!("{version}.dfp"),
            &bytes,
            Manifest::parse(&text).expect("parse"),
            &texts,
        )
        .expect("add");
}

fn now() -> u64 {
    super::now_ms()
}

fn settings_for(dir: &Path) -> Arc<SettingsService> {
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    settings
        .set(
            "marketplace.repositories",
            json!([{ "name": "Company", "url": dir.display().to_string(), "root": dir.join("1.root.json").display().to_string() }]),
        )
        .expect("repositories");
    settings
}

#[test]
fn plugins_on_offer_install_update_and_are_disabled_once_revoked() {
    let f = fixture("en-US");
    std::fs::create_dir_all(f.user.root()).expect("user");
    let disabled = DisabledList::load(f.user.disabled_list()).expect("disabled");
    assert!(f.load(&disabled).is_empty());
    let repository = tempfile::tempdir().expect("repository");
    let mut editor = RepositoryEditor::create(repository.path().to_path_buf(), keys(), now(), DAY)
        .expect("create");
    add(&mut editor, NOTES, "1.0.0", ">=0.0.0", "Notes");
    add(&mut editor, NOTES, "1.1.0", ">=0.0.0", "Notes");
    add(
        &mut editor,
        "org.example.future",
        "1.0.0",
        ">=99.0.0",
        "Future",
    );
    editor.publish(now()).expect("publish");

    let settings = settings_for(repository.path());
    let cache = tempfile::tempdir().expect("cache");
    let marketplace = Marketplace::new(
        Arc::clone(&f.plugins),
        Arc::new(Downloads::new(Arc::clone(&settings))),
        settings,
    );
    marketplace.set_cache(cache.path().to_path_buf());
    assert!(!marketplace.view().refreshed);
    let view = marketplace.refresh();
    assert!(view.refreshed);
    assert_eq!(view.repositories[0].name, "Company");
    assert_eq!(view.repositories[0].problem, None);

    // The newest version this IDE can run; a plugin for a later platform is left out.
    let entries = marketplace.entries("", "zh-CN");
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(
        (entry.id.as_str(), entry.version.as_str()),
        (NOTES, "1.1.0")
    );
    assert_eq!(entry.name, "Notes");
    assert_eq!(entry.installed, None);
    assert_eq!(marketplace.entries("everyone", "en").len(), 1);
    assert!(marketplace.entries("zzz", "en").is_empty());

    // Installing goes through the same review as a package from disk.
    let staged = marketplace
        .stage(&entry.repository, &entry.path)
        .expect("stage");
    assert_eq!(staged.version, "1.1.0");
    f.plugins
        .install(&staged.token, &BTreeSet::new())
        .expect("install");
    let entry = &marketplace.entries("", "en")[0];
    assert_eq!(
        (entry.installed.as_deref(), entry.update),
        (Some("1.1.0"), false)
    );

    // A newer version is an update.
    add(&mut editor, NOTES, "1.2.0", ">=0.0.0", "Notes");
    editor.publish(now()).expect("publish");
    assert_eq!(marketplace.refresh().updates, 1);
    assert!(marketplace.entries("", "en")[0].update);

    // Revoking the installed version disables it.
    editor.revoke(NOTES, "1.1.0", "malware");
    editor.publish(now()).expect("publish");
    let view = marketplace.refresh();
    assert_eq!(view.revoked.len(), 1);
    assert_eq!(view.revoked[0].reason, "malware");
    let record = f
        .plugins
        .registry()
        .get(&PluginId::parse(NOTES).expect("id"))
        .expect("record");
    assert_eq!(record.state, PluginState::Disabled);
    assert_eq!(
        marketplace
            .stage("nowhere", "x/y.dfp")
            .expect_err("unknown")
            .code(),
        "marketplace.repository-unknown"
    );
}

#[test]
fn a_repository_that_cannot_be_read_is_reported() {
    let f = fixture("en-US");
    let missing = tempfile::tempdir().expect("dir");
    let settings = settings_for(&missing.path().join("none"));
    let marketplace = Marketplace::new(
        Arc::clone(&f.plugins),
        Arc::new(Downloads::new(Arc::clone(&settings))),
        settings,
    );
    let view = marketplace.refresh();
    assert_eq!(
        view.repositories[0].problem.as_ref().map(Error::code),
        Some("marketplace.root-unreadable")
    );
    assert!(marketplace.entries("", "en").is_empty());
}
