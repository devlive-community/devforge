use std::path::{Path, PathBuf};

use devforge_store::Store;
use tempfile::TempDir;

use super::Registry;
use crate::model::{
    Arch, Toolchain, ToolchainId, ToolchainKind, ToolchainRequirement, ToolchainSource, Version,
};

struct Fixture {
    dir: TempDir,
    registry: Registry,
}

fn fixture() -> Fixture {
    Fixture {
        dir: tempfile::tempdir().expect("temp"),
        registry: Registry::new(Store::in_memory().expect("store")).expect("registry"),
    }
}

impl Fixture {
    /// A folder for a toolchain.
    fn home(&self, name: &str) -> PathBuf {
        let home = self.dir.path().join(name);
        std::fs::create_dir_all(&home).expect("home");
        home
    }

    fn add(&self, kind: &str, vendor: Option<&str>, version: &str, arch: Arch) -> ToolchainId {
        let name = format!(
            "{kind}-{}-{version}-{}",
            vendor.unwrap_or("x"),
            arch.as_str()
        );
        let toolchain = toolchain(kind, vendor, version, arch, &self.home(&name));
        self.registry.add(toolchain).expect("add").id
    }
}

fn toolchain(
    kind: &str,
    vendor: Option<&str>,
    version: &str,
    arch: Arch,
    home: &Path,
) -> Toolchain {
    Toolchain::new(
        ToolchainKind::new(kind).expect("kind"),
        vendor.map(String::from),
        Version::parse(version).expect("version"),
        arch,
        home.to_path_buf(),
        ToolchainSource::Detected { how: "test".into() },
    )
}

fn requirement(json: serde_json::Value) -> ToolchainRequirement {
    serde_json::from_value(json).expect("requirement")
}

fn ids(entries: &[super::Entry]) -> Vec<&str> {
    entries
        .iter()
        .map(|entry| entry.toolchain.id.as_str())
        .collect()
}

#[test]
fn toolchains_are_listed_by_kind_then_newest_version() {
    let f = fixture();
    let host = Arch::host();
    f.add("jdk", Some("temurin"), "17.0.13", host);
    f.add("maven", None, "3.9.9", Arch::Any);
    f.add("jdk", Some("zulu"), "21.0.5", host);
    f.add("jdk", Some("temurin"), "21.0.5", host);
    let all = f.registry.list(None).expect("list");
    let h = host.as_str();
    assert_eq!(
        ids(&all),
        vec![
            format!("jdk:temurin:21.0.5:{h}"),
            format!("jdk:zulu:21.0.5:{h}"),
            format!("jdk:temurin:17.0.13:{h}"),
            "maven:-:3.9.9:any".to_string(),
        ]
    );
    let maven = ToolchainKind::new("maven").expect("kind");
    assert_eq!(
        ids(&f.registry.list(Some(&maven)).expect("list")),
        vec!["maven:-:3.9.9:any"]
    );
}

#[test]
fn adding_fills_the_id_and_updates_in_place() {
    let f = fixture();
    let home = f.home("jdk21");
    let mut first = toolchain("jdk", Some("temurin"), "21.0.5", Arch::X64, &home);
    first.id = ToolchainId::default();
    let added = f.registry.add(first.clone()).expect("add");
    assert_eq!(added.id.as_str(), "jdk:temurin:21.0.5:x64");
    assert!(!added.updated && added.replaced.is_empty());

    first.features.insert("javafx".into());
    let again = f.registry.add(first).expect("again");
    assert!(again.updated);
    let stored = f.registry.get(&again.id).expect("get").expect("stored");
    assert!(stored.features.contains("javafx"));
    assert_eq!(f.registry.list(None).expect("list").len(), 1);
}

#[test]
fn one_folder_holds_one_toolchain() {
    let f = fixture();
    let home = f.home("jdk");
    let old = f
        .registry
        .add(toolchain("jdk", None, "21", Arch::X64, &home))
        .expect("old")
        .id;
    f.registry.set_default(&old).expect("default");
    // Detected again with more facts: the vendor and the full version.
    let added = f
        .registry
        .add(toolchain(
            "jdk",
            Some("temurin"),
            "21.0.5+11",
            Arch::X64,
            &home,
        ))
        .expect("new");
    assert_eq!(added.replaced, vec![old.clone()]);
    assert!(f.registry.get(&old).expect("get").is_none());
    let jdk = ToolchainKind::new("jdk").expect("kind");
    let default = f.registry.default_of(&jdk).expect("default").expect("set");
    assert_eq!(default.id, added.id);
}

#[test]
fn a_missing_folder_is_refused_on_adding() {
    let f = fixture();
    let gone = f.dir.path().join("nowhere");
    let error = f
        .registry
        .add(toolchain("jdk", None, "21", Arch::X64, &gone))
        .expect_err("missing");
    assert_eq!(error.code(), "toolchain.home-missing");
}

#[test]
fn removing_forgets_the_toolchain_and_its_default() {
    let f = fixture();
    let id = f.add("jdk", Some("temurin"), "21", Arch::X64);
    f.registry.set_default(&id).expect("default");
    f.registry.remove(&id).expect("remove");
    assert!(f.registry.list(None).expect("list").is_empty());
    let jdk = ToolchainKind::new("jdk").expect("kind");
    assert!(f.registry.default_of(&jdk).expect("default").is_none());
    let error = f.registry.remove(&id).expect_err("gone");
    assert_eq!(error.code(), "toolchain.unknown");
    let error = f.registry.set_default(&id).expect_err("gone");
    assert_eq!(error.code(), "toolchain.unknown");
}

#[test]
fn one_default_per_kind() {
    let f = fixture();
    let a = f.add("jdk", Some("temurin"), "21", Arch::X64);
    let b = f.add("jdk", Some("zulu"), "17", Arch::X64);
    let m = f.add("maven", None, "3.9.9", Arch::Any);
    f.registry.set_default(&a).expect("a");
    f.registry.set_default(&m).expect("m");
    f.registry.set_default(&b).expect("b");
    let defaults: Vec<String> = f
        .registry
        .list(None)
        .expect("list")
        .into_iter()
        .filter(|entry| entry.default)
        .map(|entry| entry.toolchain.id.to_string())
        .collect();
    assert_eq!(defaults, vec![b.to_string(), m.to_string()]);
}

#[test]
fn find_prefers_the_default_then_the_newest_for_this_machine() {
    let f = fixture();
    let host = Arch::host();
    let other = if host == Arch::X64 {
        Arch::Aarch64
    } else {
        Arch::X64
    };
    let jdk17 = f.add("jdk", Some("temurin"), "17.0.13", host);
    let jdk21 = f.add("jdk", Some("temurin"), "21.0.5", host);
    f.add("jdk", Some("temurin"), "23", other);
    f.add("jdk", Some("temurin"), "24-ea", host);

    let any = requirement(serde_json::json!({ "kind": "jdk" }));
    let found = f.registry.find(&any, host).expect("find").expect("some");
    assert_eq!(found.id, jdk21, "newest release that runs here");

    f.registry.set_default(&jdk17).expect("default");
    let found = f.registry.find(&any, host).expect("find").expect("some");
    assert_eq!(found.id, jdk17, "the default when it qualifies");

    let java21 = requirement(serde_json::json!({ "kind": "jdk", "version": "21" }));
    let found = f.registry.find(&java21, host).expect("find").expect("some");
    assert_eq!(found.id, jdk21, "not the default when it does not");

    let java25 = requirement(serde_json::json!({ "kind": "jdk", "version": "25" }));
    assert!(f.registry.find(&java25, host).expect("find").is_none());
}

#[test]
fn toolchains_whose_folder_went_are_listed_missing_and_never_found() {
    let f = fixture();
    let id = f.add("jdk", Some("temurin"), "21", Arch::host());
    let home = f.registry.get(&id).expect("get").expect("some").home;
    std::fs::remove_dir(&home).expect("remove");
    let entries = f.registry.list(None).expect("list");
    assert!(entries[0].missing);
    let any = requirement(serde_json::json!({ "kind": "jdk" }));
    assert!(f.registry.find(&any, Arch::host()).expect("find").is_none());
}

#[test]
fn the_registry_survives_reopening() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join("data").join("toolchains.db");
    let home = dir.path().join("jdk");
    std::fs::create_dir(&home).expect("home");
    let id = {
        let registry = Registry::open(&file).expect("open");
        let id = registry
            .add(toolchain("jdk", Some("temurin"), "21", Arch::X64, &home))
            .expect("add")
            .id;
        registry.set_default(&id).expect("default");
        id
    };
    let registry = Registry::open(&file).expect("reopen");
    let entries = registry.list(None).expect("list");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].toolchain.id, id);
    assert!(entries[0].default);
}

#[test]
fn a_project_keeps_one_toolchain_per_kind() {
    let f = fixture();
    let old = f.add("jdk", Some("temurin"), "17.0.9", Arch::host());
    let new = f.add("jdk", Some("zulu"), "21.0.2", Arch::host());
    let jdk = ToolchainKind::new("jdk").expect("kind");
    assert!(
        f.registry
            .bound("/work/app", &jdk)
            .expect("bound")
            .is_none()
    );
    f.registry.bind("/work/app", &old).expect("bind");
    f.registry.bind("/work/app", &new).expect("rebind");
    let bound = f
        .registry
        .bound("/work/app", &jdk)
        .expect("bound")
        .expect("one");
    assert_eq!(bound.id, new);
    assert!(
        f.registry
            .bound("/work/other", &jdk)
            .expect("bound")
            .is_none()
    );
    // A toolchain the registry forgot answers nothing.
    f.registry.remove(&new).expect("remove");
    assert!(
        f.registry
            .bound("/work/app", &jdk)
            .expect("bound")
            .is_none()
    );
    let unknown = ToolchainId::parse("jdk:x:1:x64").expect("id");
    assert!(f.registry.bind("/work/app", &unknown).is_err());
}

#[test]
fn what_the_user_chose_for_a_project_goes_before_what_it_was_given() {
    let f = fixture();
    let given = f.add("jdk", Some("temurin"), "25", Arch::host());
    let chosen = f.add("jdk", Some("zulu"), "11.0.2", Arch::host());
    let jdk = ToolchainKind::new("jdk").expect("kind");
    let used = |project: &str| {
        let bound = f.registry.bound(project, &jdk).expect("bound");
        bound.map(|toolchain| toolchain.id)
    };
    f.registry.bind("/work/app", &given).expect("bind");
    f.registry
        .choose("/work/app", &jdk, Some(&chosen))
        .expect("choose");
    assert_eq!(used("/work/app"), Some(chosen.clone()));
    assert_eq!(used("/work/other"), None);
    f.registry.choose("/work/app", &jdk, None).expect("back");
    assert_eq!(used("/work/app"), Some(given));
    let maven = ToolchainKind::new("maven").expect("kind");
    let wrong = f.registry.choose("/work/app", &maven, Some(&chosen));
    assert_eq!(wrong.expect_err("kind").code(), "toolchain.unknown");
}

#[test]
fn the_same_version_in_another_folder_is_another_toolchain() {
    let f = fixture();
    let (one, two) = (f.home("one"), f.home("two"));
    let python = |home: &Path| toolchain("python", None, "3.12.1", Arch::X64, home);
    let first = f.registry.add(python(&one)).expect("first").id;
    let second = f.registry.add(python(&two)).expect("second").id;
    assert_eq!(first.as_str(), "python:-:3.12.1:x64");
    assert!(second.as_str().starts_with("python:-:3.12.1:x64:"));
    assert_eq!(
        ToolchainId::parse(second.as_str()).expect("id"),
        second,
        "an id that says its folder reads back"
    );
    // Found again, each stays what it was.
    for (home, id) in [(&two, &second), (&one, &first)] {
        let again = f.registry.add(python(home)).expect("again");
        assert_eq!((&again.id, again.updated), (id, true));
    }
    assert_eq!(f.registry.list(None).expect("list").len(), 2);

    // One whose folder is gone gives its place.
    std::fs::remove_dir_all(&one).expect("remove");
    let third = f.registry.add(python(&f.home("three"))).expect("third").id;
    assert_eq!(third, first);
}

#[test]
fn a_folder_may_hold_toolchains_of_several_kinds() {
    let f = fixture();
    let home = f.home("shared");
    for kind in ["go", "node"] {
        let added = f.registry.add(toolchain(kind, None, "1", Arch::X64, &home));
        assert!(added.expect("add").replaced.is_empty());
    }
    assert_eq!(f.registry.list(None).expect("list").len(), 2);
}

#[test]
fn a_projects_choice_follows_an_upgrade_in_its_folder() {
    let f = fixture();
    let home = f.home("node");
    let node = |version: &str| toolchain("node", None, version, Arch::X64, &home);
    let old = f.registry.add(node("22.1.0")).expect("old").id;
    let kind = ToolchainKind::new("node").expect("kind");
    f.registry.choose("/p", &kind, Some(&old)).expect("choose");
    let new = f.registry.add(node("22.2.0")).expect("new").id;
    let chosen = f.registry.chosen("/p", &kind).expect("chosen");
    assert_eq!(chosen.map(|toolchain| toolchain.id), Some(new));
}

#[test]
fn what_a_project_no_longer_asks_for_is_not_kept() {
    let f = fixture();
    let go = f.add("go", None, "1.22.0", Arch::X64);
    let jdk = f.add("jdk", None, "21", Arch::X64);
    f.registry.bind("/p", &go).expect("bind");
    f.registry.bind("/p", &jdk).expect("bind");
    let kind = |name: &str| ToolchainKind::new(name).expect("kind");
    f.registry.keep_bound("/p", &[kind("jdk")]).expect("keep");
    let bound = |name: &str| f.registry.bound("/p", &kind(name)).expect("bound");
    assert!(bound("go").is_none());
    assert!(bound("jdk").is_some());
}
