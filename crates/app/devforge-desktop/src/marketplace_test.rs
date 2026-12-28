use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use devforge_base::{Error, PluginId};
use devforge_plugin_manager::{DisabledList, PackageBuilder, PluginState};
use devforge_plugin_manifest::Manifest;
use devforge_plugin_repository::{RepositoryEditor, RepositoryKeys, Texts};
use devforge_plugin_sign::KeyPair;
use serde_json::json;

use super::{Marketplace, Official, repository_fetch};
use crate::downloads::Downloads;
use crate::marketplace_service::{Service, tests::Fake};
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
        .stage(&entry.repository, &entry.path, "en")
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
            .stage("nowhere", "x/y.dfp", "en")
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

/// Object stores say 403 of a file they do not have when their files may not be listed: a
/// repository there has no newer root, and reads as any other.
#[test]
fn a_store_that_refuses_the_file_it_lacks_has_no_newer_root() {
    let store = Fake::start(|request, _| {
        let known = request.starts_with("GET /timestamp.json ");
        let status = if known { "200 OK" } else { "403 Forbidden" };
        (status.to_string(), b"{}".to_vec())
    });
    let dir = tempfile::tempdir().expect("settings");
    let downloads = Arc::new(Downloads::new(settings_for(dir.path())));
    let fetch = repository_fetch(&store.base, &downloads);
    assert_eq!(fetch.fetch("2.root.json", 1024).expect("none"), None);
    assert!(fetch.fetch("timestamp.json", 1024).expect("read").is_some());
    // Of any other file the refusal is the trouble to tell of.
    let error = fetch.fetch("targets.json", 1024).expect_err("refused");
    assert_eq!(error.code(), "download.http-status");
}

/// Adds a package with `more` in its manifest.
fn publish(editor: &mut RepositoryEditor, id: &str, plugin: &str, more: &str) {
    let text = format!(
        "schema = 1\n[plugin]\nid = \"{id}\"\nname = \"plugin.name\"\nversion = \"1.0.0\"\n{plugin}\n{more}\n"
    );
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
        [("name".to_string(), id.to_string())].into(),
    )]
    .into();
    editor
        .add_package(
            "1.0.0.dfp",
            &bytes,
            Manifest::parse(&text).expect("parse"),
            &texts,
        )
        .expect("add");
}

/// The official repository in a folder, its packages through a download service that gives paid
/// ones to the license key `good`.
struct Store {
    fixture: crate::plugins::tests::Fixture,
    marketplace: Arc<Marketplace>,
    service: Fake,
    settings: Arc<SettingsService>,
    key: Arc<std::sync::Mutex<Option<String>>>,
    _dirs: [tempfile::TempDir; 2],
}

fn store(fill: impl FnOnce(&mut RepositoryEditor)) -> Store {
    let fixture = fixture("en-US");
    std::fs::create_dir_all(fixture.user.root()).expect("user");
    let disabled = DisabledList::load(fixture.user.disabled_list()).expect("disabled");
    assert!(fixture.load(&disabled).is_empty());
    let (dir, cache) = (
        tempfile::tempdir().expect("repository"),
        tempfile::tempdir().expect("cache"),
    );
    let mut editor =
        RepositoryEditor::create(dir.path().to_path_buf(), keys(), now(), DAY).expect("create");
    fill(&mut editor);
    editor.publish(now()).expect("publish");
    let files = dir.path().join("targets");
    let service = Fake::start(move |request, base| {
        let path = request.split(' ').nth(1).unwrap_or_default();
        if let Some(rest) = path.strip_prefix("/plugins/") {
            let id = rest.split('/').next().unwrap_or_default();
            if path.ends_with("source=ultimate") && !request.contains("Bearer good") {
                return (
                    "403 Forbidden".to_string(),
                    br#"{"error":"license_revoked"}"#.to_vec(),
                );
            }
            return (
                format!(
                    "302 Found\r\nLocation: {base}/files/{id}/1.0.0.dfp\r\nX-Forge-Attempt-Id: {id}\r\nX-Forge-Receipt: r"
                ),
                Vec::new(),
            );
        }
        match path.strip_prefix("/files/") {
            Some(file) => (
                "200 OK".to_string(),
                std::fs::read(files.join(file)).expect("file"),
            ),
            None => ("200 OK".to_string(), b"{}".to_vec()),
        }
    });
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings = Arc::new(SettingsService::new(&platform, None).expect("settings"));
    let marketplace = Arc::new(Marketplace::new(
        Arc::clone(&fixture.plugins),
        Arc::new(Downloads::new(Arc::clone(&settings))),
        Arc::clone(&settings),
    ));
    marketplace.set_cache(cache.path().to_path_buf());
    fixture
        .plugins
        .set_catalog(vec![Marketplace::packages_in(cache.path())]);
    marketplace.set_official(Official {
        url: dir.path().display().to_string(),
        root: std::fs::read(dir.path().join("1.root.json")).expect("root"),
        service: Some(Service::hasty(&service.base)),
    });
    let key: Arc<std::sync::Mutex<Option<String>>> = Arc::default();
    let held = Arc::clone(&key);
    marketplace.set_license(move || held.lock().expect("key").clone());
    let view = marketplace.refresh();
    assert_eq!(view.repositories[0].problem, None);
    Store {
        fixture,
        marketplace,
        service,
        settings,
        key,
        _dirs: [dir, cache],
    }
}

impl Store {
    fn installed(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .fixture
            .plugins
            .registry()
            .list()
            .iter()
            .map(|r| r.manifest.id().to_string())
            .filter(|id| id.starts_with("org.example."))
            .collect();
        ids.sort();
        ids
    }

    fn hold(&self, key: &str) {
        *self.key.lock().expect("key") = Some(key.to_string());
    }
}

fn ids(names: &[&str]) -> Vec<PluginId> {
    names
        .iter()
        .map(|id| PluginId::parse(id).expect("id"))
        .collect()
}

const NEEDS_BASE: &str = "[dependencies]\n\"org.example.base\" = \">=1.0.0\"";

#[test]
fn what_a_plugin_needs_is_downloaded_reviewed_and_installed_with_it() {
    let s = store(|editor| {
        publish(editor, "org.example.base", "", "");
        publish(editor, "org.example.middle", "", NEEDS_BASE);
        publish(
            editor,
            "org.example.top",
            "",
            "[dependencies]\n\"org.example.middle\" = \">=1.0.0\"",
        );
        publish(
            editor,
            "org.example.lost",
            "",
            "[dependencies]\n\"org.example.middle\" = \">=1.0.0\"\n\"org.example.nowhere\" = \">=1.0.0\"",
        );
    });
    let staged = s
        .marketplace
        .stage("official", "org.example.lost/1.0.0.dfp", "en")
        .expect("stage");
    let review = staged.pack.expect("review");
    assert_eq!(review.missing, ids(&["org.example.nowhere"]));
    s.fixture.plugins.discard(&staged.token).expect("discard");
    let done = s.marketplace.install_all(&ids(&["org.example.lost"]), "en");
    assert_eq!(done.failed[0].error.code(), "marketplace.members-missing");
    assert!(s.installed().is_empty());

    let staged = s
        .marketplace
        .stage("official", "org.example.top/1.0.0.dfp", "en")
        .expect("stage");
    let review = staged.pack.expect("review");
    assert_eq!(review.members.len(), 2);
    assert!(review.missing.is_empty());
    s.fixture
        .plugins
        .install(&staged.token, &BTreeSet::new())
        .expect("install");
    assert_eq!(
        s.installed(),
        ["org.example.base", "org.example.middle", "org.example.top"]
    );
    // Nothing of the download is left.
    assert!(!Marketplace::packages_in(s._dirs[1].path()).exists());
}

#[test]
fn a_paid_plugin_needs_a_license_and_a_failed_download_installs_nothing() {
    let s = store(|editor| {
        publish(editor, "org.example.base", "", "");
        publish(
            editor,
            "org.example.paid",
            "edition = \"ultimate\"",
            NEEDS_BASE,
        );
        publish(
            editor,
            "org.example.pack",
            "kind = \"pack\"\nedition = \"ultimate\"",
            "[pack]\nmembers = [{ id = \"org.example.paid\", version = \">=1.0.0\" }]",
        );
    });
    let paid = ids(&["org.example.pack"]);
    let locked = |id: &str| {
        s.marketplace
            .entries("", "en")
            .into_iter()
            .find(|e| e.id == id)
            .expect("entry")
            .locked
    };
    assert!(locked("org.example.paid") && !locked("org.example.base"));
    let done = s.marketplace.install_all(&paid, "en");
    assert_eq!(done.failed[0].error.code(), "marketplace.license.required");
    s.hold("bad");
    assert!(!locked("org.example.paid"));
    let done = s.marketplace.install_all(&paid, "en");
    assert_eq!(done.failed[0].error.code(), "marketplace.license.revoked");
    assert!(s.installed().is_empty());

    s.hold("good");
    let done = s.marketplace.install_all(&paid, "en");
    assert_eq!((done.installed, done.failed), (paid, Vec::new()));
    assert_eq!(
        s.installed(),
        ["org.example.base", "org.example.pack", "org.example.paid"]
    );
    // What arrived is counted, in the background.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let counted = || {
        s.service
            .asked()
            .iter()
            .filter(|r| r.starts_with("POST /downloads/"))
            .count()
    };
    while counted() < 3 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(counted(), 3);
}

#[test]
fn who_had_a_moved_plugin_gets_it_installed_and_a_first_run_does_not() {
    let fill = |editor: &mut RepositoryEditor| {
        publish(editor, "org.example.free", "", "");
        publish(editor, "org.example.paid", "edition = \"ultimate\"", "");
    };
    let moved = ids(&["org.example.free", "org.example.paid"]);
    let database = || Arc::new(devforge_store::Store::in_memory().expect("store"));

    let fresh = store(fill);
    fresh
        .marketplace
        .adopt(database(), &moved, false)
        .expect("adopt");
    fresh.marketplace.install_moved();
    assert!(fresh.installed().is_empty());

    let s = store(fill);
    let kept = database();
    s.marketplace
        .adopt(Arc::clone(&kept), &moved, true)
        .expect("adopt");
    assert_eq!(s.marketplace.view().moved, 2);
    s.marketplace.install_moved();
    // The paid one waits for a license.
    assert_eq!(s.installed(), ["org.example.free"]);
    assert_eq!(s.marketplace.view().moved, 1);
    s.hold("good");
    s.marketplace.install_moved();
    assert_eq!(s.installed(), ["org.example.free", "org.example.paid"]);
    assert_eq!(s.marketplace.view().moved, 0);

    // One removed since does not come back.
    s.fixture.plugins.uninstall(&moved[0]).expect("uninstall");
    s.marketplace.install_moved();
    assert_eq!(s.installed(), ["org.example.paid"]);
}

#[test]
fn the_first_run_offers_packs_and_languages_no_pack_brings() {
    let s = store(|editor| {
        publish(editor, "org.example.one", "category = \"language\"", "");
        publish(editor, "org.example.two", "category = \"language\"", "");
        publish(editor, "org.example.tool", "", "");
        publish(
            editor,
            "org.example.pack",
            "kind = \"pack\"",
            "[pack]\nmembers = [{ id = \"org.example.one\", version = \">=1.0.0\" }]",
        );
    });
    let stacks = s.marketplace.stacks("en");
    let found: Vec<(&str, usize)> = stacks.iter().map(|s| (s.id.as_str(), s.members)).collect();
    assert_eq!(found, [("org.example.pack", 1), ("org.example.two", 0)]);
}

#[test]
fn a_file_nothing_installed_knows_gets_its_plugins_suggested() {
    let language = |ends: &str| {
        format!(
            "[[extensions.\"org.devlive.devforge.platform.language\"]]\nid = \"x\"\nextensions = [\"{ends}\"]\nfilenames = [\"Buildfile\"]"
        )
    };
    let s = store(|editor| {
        publish(editor, "org.example.one", "", &language(".one"));
        publish(editor, "org.example.other", "", &language(".other"));
        publish(
            editor,
            "org.example.paid",
            "edition = \"ultimate\"",
            &language(".one"),
        );
        publish(editor, "org.example.tool", "", "");
    });
    let of = |name: &str| {
        let crate::marketplace::Suggested { kind, plugins } = s.marketplace.for_file(name, "en");
        let plugins: Vec<String> = plugins.into_iter().map(|entry| entry.id).collect();
        (kind.unwrap_or_default(), plugins.join(" "))
    };
    let none = (String::new(), String::new());
    let one = (
        ".one".to_string(),
        "org.example.one org.example.paid".to_string(),
    );
    assert_eq!(of("A.ONE"), one);
    assert_eq!(of("Buildfile").0, "Buildfile");
    assert_eq!(of("a.txt"), none);

    let off = serde_json::json!([".one"]);
    s.settings
        .set("marketplace.notSuggested", off)
        .expect("set");
    assert_eq!(of("a.one"), none);
    assert_eq!(of("a.other").0, ".other");
    s.settings
        .set("marketplace.notSuggested", serde_json::json!([]))
        .expect("set");

    let done = s.marketplace.install_all(&ids(&["org.example.one"]), "en");
    assert!(done.failed.is_empty(), "{done:?}");
    assert_eq!(of("a.one"), none, "one that knows them is there");
}
