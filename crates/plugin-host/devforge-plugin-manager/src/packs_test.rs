use std::collections::BTreeSet;
use std::path::PathBuf;

use devforge_base::PluginId;
use devforge_plugin_manifest::Manifest;

use super::super::tests::{World, applied, depends_on, id, manifest, names};
use super::pack_changes;
use crate::{ChangeOutcome, InstallReason, Origin};

/// A pack; each member is `(name, version requirement, optional)`.
fn pack(name: &str, version: &str, members: &[(&str, &str, bool)]) -> Manifest {
    let list: Vec<String> = members
        .iter()
        .map(|(member, req, optional)| {
            format!(
                "{{ id = \"org.devlive.devforge.{member}\", version = \"{req}\", optional = {optional} }}"
            )
        })
        .collect();
    Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.{name}\"\nkind = \"pack\"\nname = \"plugin.{name}.name\"\nversion = \"{version}\"\n[compatibility]\nplatform = \"^1.0\"\n[pack]\nmembers = [{}]\n",
        list.join(", ")
    ))
    .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn plain(name: &str) -> (Manifest, PathBuf) {
    (manifest(name, "1.0.0", "", ""), PathBuf::from("/plugins"))
}

fn reasons(world: &World, name: &str) -> BTreeSet<InstallReason> {
    world
        .manager
        .plugins()
        .get(&id(name))
        .unwrap_or_else(|| panic!("{name} installed"))
        .reasons
}

fn by_pack(name: &str) -> InstallReason {
    InstallReason::Pack(id(name))
}

fn install_pack(
    world: &World,
    manifest: Manifest,
    available: Vec<(Manifest, PathBuf)>,
    skip: &[&str],
) -> devforge_base::Result<ChangeOutcome> {
    let skip: BTreeSet<PluginId> = skip.iter().map(|name| id(name)).collect();
    world.manager.install_pack(
        manifest,
        PathBuf::from("/plugins"),
        available,
        &skip,
        Origin::User,
        InstallReason::Explicit,
    )
}

fn installed(world: &World) -> Vec<String> {
    world
        .manager
        .plugins()
        .list()
        .iter()
        .map(|record| {
            record
                .id()
                .as_str()
                .trim_start_matches("org.devlive.devforge.")
                .to_string()
        })
        .collect()
}

fn java() -> Manifest {
    pack(
        "pack.java",
        "1.0.0",
        &[
            ("java", "^1", false),
            ("maven", "^1", false),
            ("lombok", "^1", true),
        ],
    )
}

#[test]
fn installs_members_with_the_pack_as_reason() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", ""));
    let outcome = install_pack(
        &world,
        java(),
        vec![plain("java"), plain("lombok"), plain("unused")],
        &[],
    )
    .expect("install");
    assert_eq!(
        applied(&outcome).0,
        &names(&["java", "lombok", "pack.java"])
    );
    assert_eq!(
        reasons(&world, "pack.java"),
        BTreeSet::from([InstallReason::Explicit])
    );
    assert_eq!(
        reasons(&world, "java"),
        BTreeSet::from([by_pack("pack.java")])
    );
    assert_eq!(
        reasons(&world, "maven"),
        BTreeSet::from([InstallReason::Explicit, by_pack("pack.java")])
    );
    assert_eq!(world.state("pack.java"), Some(crate::PluginState::Resolved));
    assert!(!installed(&world).contains(&"unused".to_string()));
}

#[test]
fn installs_packs_inside_packs() {
    let world = World::new();
    let spring = pack(
        "pack.spring",
        "1.0.0",
        &[("pack.java", "^1", false), ("spring", "^1", false)],
    );
    let available = vec![
        (java(), PathBuf::from("/plugins")),
        plain("java"),
        plain("maven"),
        plain("spring"),
    ];
    install_pack(&world, spring, available, &["lombok"]).expect("install");
    assert_eq!(
        reasons(&world, "pack.java"),
        BTreeSet::from([by_pack("pack.spring")])
    );
    assert_eq!(
        reasons(&world, "java"),
        BTreeSet::from([by_pack("pack.java")])
    );
    assert_eq!(
        reasons(&world, "spring"),
        BTreeSet::from([by_pack("pack.spring")])
    );
    assert!(!installed(&world).contains(&"lombok".to_string()));
}

#[test]
fn a_failed_pack_install_changes_nothing() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", ""));

    // A required member cannot be skipped.
    let error = install_pack(&world, java(), vec![plain("java")], &["maven"]).expect_err("skip");
    assert_eq!(error.code(), "plugin.pack.install-failed");
    assert_eq!(
        error.cause().map(|e| e.code()),
        Some("plugin.pack.member-required")
    );

    // A missing member rolls back the members already installed and the reasons added.
    let error = install_pack(&world, java(), vec![plain("java")], &[]).expect_err("missing");
    assert_eq!(
        error.cause().map(|e| e.code()),
        Some("plugin.pack.member-missing")
    );
    assert_eq!(installed(&world), ["maven"]);
    assert_eq!(
        reasons(&world, "maven"),
        BTreeSet::from([InstallReason::Explicit])
    );

    // A member outside the version range is refused.
    let old_java = (manifest("java", "0.9.0", "", ""), PathBuf::from("/plugins"));
    let error =
        install_pack(&world, java(), vec![old_java, plain("lombok")], &[]).expect_err("version");
    assert_eq!(
        error.cause().map(|e| e.code()),
        Some("plugin.pack.member-version")
    );
    assert_eq!(installed(&world), ["maven"]);

    // A member that needs a restart leaves everything as it was.
    let fixed = (
        manifest("java", "1.0.0", "dynamic = false", ""),
        PathBuf::from("/plugins"),
    );
    let outcome = install_pack(&world, java(), vec![plain("lombok"), fixed], &[]).expect("restart");
    assert!(matches!(outcome, ChangeOutcome::RestartRequired { .. }));
    assert_eq!(installed(&world), ["maven"]);
    assert_eq!(
        reasons(&world, "maven"),
        BTreeSet::from([InstallReason::Explicit])
    );
}

#[test]
fn uninstalling_a_pack_removes_only_what_it_brought() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", ""));
    install_pack(&world, java(), vec![plain("java"), plain("lombok")], &[]).expect("java");
    // Another pack shares lombok; a dependency came with java.
    install_pack(
        &world,
        pack("pack.quality", "1.0.0", &[("lombok", "^1", false)]),
        vec![],
        &[],
    )
    .expect("quality");
    let jdk = manifest("jdk", "1.0.0", "", "");
    world
        .manager
        .install(
            jdk,
            PathBuf::from("/plugins"),
            Origin::User,
            BTreeSet::from([InstallReason::Dependency(id("java"))]),
        )
        .expect("jdk");

    let plan = world.manager.removal_plan(&id("pack.java")).expect("plan");
    assert_eq!(plan, vec![id("pack.java"), id("java"), id("jdk")]);

    let outcome = world
        .manager
        .uninstall_with_orphans(&id("pack.java"))
        .expect("uninstall");
    assert_eq!(applied(&outcome).0, &names(&["java", "jdk"]));
    assert_eq!(installed(&world), ["lombok", "maven", "pack.quality"]);
    assert_eq!(
        reasons(&world, "maven"),
        BTreeSet::from([InstallReason::Explicit])
    );
    assert_eq!(
        reasons(&world, "lombok"),
        BTreeSet::from([by_pack("pack.quality")])
    );
}

#[test]
fn a_dependency_still_required_by_a_survivor_stays() {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", ""));
    world
        .manager
        .install(
            manifest("spring", "1.0.0", "", &depends_on("maven")),
            PathBuf::from("/plugins"),
            Origin::User,
            BTreeSet::from([InstallReason::Explicit]),
        )
        .expect("spring");
    install_pack(
        &world,
        pack("pack.build", "1.0.0", &[("gradle", "^1", false)]),
        vec![(
            manifest("gradle", "1.0.0", "", &depends_on("maven")),
            PathBuf::from("/plugins"),
        )],
        &[],
    )
    .expect("pack");
    // maven is explicit, so only the pack and gradle go.
    assert_eq!(
        world.manager.removal_plan(&id("pack.build")).expect("plan"),
        vec![id("pack.build"), id("gradle")]
    );
}

#[test]
fn updating_a_pack_installs_new_members_and_orphans_dropped_ones() {
    let world = World::new();
    install_pack(
        &world,
        java(),
        vec![plain("java"), plain("maven"), plain("lombok")],
        &[],
    )
    .expect("install");
    assert!(world.manager.orphans().is_empty());

    let next = pack(
        "pack.java",
        "1.1.0",
        &[
            ("java", "^1", false),
            ("maven", "^1", false),
            ("gradle", "^1", false),
        ],
    );
    let outcome = world
        .manager
        .update_pack(
            next,
            PathBuf::from("/plugins"),
            vec![plain("gradle")],
            &BTreeSet::new(),
        )
        .expect("update");
    assert_eq!(applied(&outcome).0, &names(&["gradle"]));
    assert_eq!(
        reasons(&world, "gradle"),
        BTreeSet::from([by_pack("pack.java")])
    );
    assert!(reasons(&world, "lombok").is_empty());
    assert_eq!(world.manager.orphans(), vec![id("lombok")]);

    // A reason pointing at a plugin that is gone keeps nothing either.
    world
        .manager
        .plugins()
        .add_reason(&id("lombok"), InstallReason::Dependency(id("gone")))
        .expect("reason");
    assert_eq!(world.manager.orphans(), vec![id("lombok")]);
}

#[test]
fn compares_member_lists() {
    let changes = pack_changes(
        &java(),
        &pack(
            "pack.java",
            "2.0.0",
            &[("java", "^2", false), ("gradle", "^1", true)],
        ),
    );
    assert_eq!(
        changes
            .added
            .iter()
            .map(|m| m.id.clone())
            .collect::<Vec<_>>(),
        vec![id("gradle")]
    );
    assert_eq!(changes.removed, vec![id("maven"), id("lombok")]);
}
