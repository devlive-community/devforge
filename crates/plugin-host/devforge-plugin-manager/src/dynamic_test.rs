use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use devforge_base::PluginId;
use devforge_ext::{ExtensionPointDescriptor, ExtensionRegistry, MessageBus};
use devforge_plugin_manifest::Manifest;
use devforge_plugin_resolver::Environment;
use semver::Version;

use super::{DynamicCheck, check_dynamic, check_dynamic_manifest};
use crate::{
    ACTIONS_POINT, InstallReason, Origin, PluginEvent, PluginRegistry, load_contributions,
};

const FIXED_POINT: &str = "org.devlive.devforge.platform.indexer";
const DYNAMIC_POINT: &str = "org.devlive.devforge.platform.projectImporter";

fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

/// A plugin manifest; `body` is appended after `[plugin]` fields.
fn manifest(name: &str, plugin_fields: &str, body: &str) -> Manifest {
    Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.{name}\"\nname = \"plugin.{name}.name\"\nversion = \"1.0.0\"\n{plugin_fields}\n{body}"
    ))
    .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn wasm(name: &str, body: &str) -> Manifest {
    manifest(name, "runtime = \"wasm\"\nentry = \"plugin.wasm\"", body)
}

struct World {
    plugins: PluginRegistry,
    extensions: ExtensionRegistry,
}

impl World {
    fn new() -> Self {
        let extensions = ExtensionRegistry::new();
        for (point, dynamic) in [
            (FIXED_POINT, false),
            (DYNAMIC_POINT, true),
            (ACTIONS_POINT, true),
        ] {
            extensions
                .declare(ExtensionPointDescriptor {
                    id: point.to_string(),
                    owner: PluginId::platform(),
                    dynamic,
                    declarative: true,
                })
                .expect("declare");
        }
        Self {
            plugins: PluginRegistry::new(
                MessageBus::new("app"),
                Environment {
                    platform: Version::new(1, 0, 0),
                    api: BTreeMap::new(),
                },
            ),
            extensions,
        }
    }

    /// Registers, resolves and loads the contributions of `manifest`; activates it if asked.
    fn add(&self, manifest: Manifest, active: bool) {
        let plugin = manifest.id().clone();
        load_contributions(&self.extensions, &manifest, &|_| true).expect("contributions");
        self.plugins
            .register(
                manifest,
                PathBuf::from("/plugins"),
                Origin::User,
                BTreeSet::from([InstallReason::Explicit]),
                false,
            )
            .expect("register");
        self.plugins
            .transition(&plugin, PluginEvent::Resolved, None)
            .expect("resolve");
        if active {
            self.plugins
                .transition(&plugin, PluginEvent::Activate, None)
                .expect("activate");
        }
    }

    fn check(&self, name: &str) -> DynamicCheck {
        check_dynamic(&self.plugins, &self.extensions, &id(name)).expect("check")
    }
}

fn reasons(check: &DynamicCheck) -> Vec<String> {
    match check {
        DynamicCheck::Dynamic { .. } => Vec::new(),
        DynamicCheck::RestartRequired { reasons, .. } => {
            reasons.iter().map(ToString::to_string).collect()
        }
    }
}

fn names(items: &[&str]) -> BTreeSet<PluginId> {
    items.iter().map(|name| id(name)).collect()
}

#[test]
fn a_plain_wasm_plugin_is_dynamic() {
    let world = World::new();
    world.add(
        wasm(
            "maven",
            "[[extensions.\"org.devlive.devforge.platform.projectImporter\"]]\nid = \"maven\"\n[[actions]]\nid = \"maven.reload\"\ncommand = \"maven.reload\"\ntext = \"action.maven.reload\"",
        ),
        true,
    );
    let check = world.check("maven");
    assert!(check.is_dynamic(), "{check:?}");
    assert!(check.cascade().is_empty());
    // Plugins without code follow the same rules.
    world.add(
        manifest(
            "bundle",
            "kind = \"pack\"",
            "[[pack.members]]\nid = \"org.devlive.devforge.maven\"\nversion = \"*\"\noptional = true",
        ),
        false,
    );
    assert!(world.check("bundle").is_dynamic());
}

#[test]
fn native_runtime_opt_out_and_fixed_points_need_a_restart() {
    let world = World::new();
    world.add(
        manifest("java", "runtime = \"native\"\nentry = \"java\"", ""),
        true,
    );
    world.add(
        manifest(
            "stubborn",
            "runtime = \"wasm\"\nentry = \"plugin.wasm\"\ndynamic = false",
            "",
        ),
        true,
    );
    world.add(
        wasm(
            "indexer",
            "[[extensions.\"org.devlive.devforge.platform.indexer\"]]\nid = \"words\"",
        ),
        true,
    );
    assert_eq!(
        reasons(&world.check("java")),
        ["plugin.dynamic.native-runtime {plugin=\"org.devlive.devforge.java\"}"]
    );
    assert_eq!(
        reasons(&world.check("stubborn")),
        ["plugin.dynamic.opted-out {plugin=\"org.devlive.devforge.stubborn\"}"]
    );
    assert_eq!(
        reasons(&world.check("indexer")),
        [format!(
            "plugin.dynamic.point-not-dynamic {{plugin=\"org.devlive.devforge.indexer\", point=\"{FIXED_POINT}\"}}"
        )]
    );
}

#[test]
fn active_dependents_are_unloaded_with_their_dependency() {
    let world = World::new();
    world.add(wasm("maven", ""), true);
    world.add(
        wasm(
            "spring",
            "[dependencies]\n\"org.devlive.devforge.maven\" = \"*\"",
        ),
        true,
    );
    world.add(
        wasm(
            "boot-tools",
            "[dependencies]\n\"org.devlive.devforge.spring\" = \"*\"",
        ),
        true,
    );
    // Resolved but not running: nothing of it has to unload.
    world.add(
        wasm(
            "idle",
            "[dependencies]\n\"org.devlive.devforge.maven\" = \"*\"",
        ),
        false,
    );
    // An optional dependency does not tie the two together.
    world.add(
        wasm(
            "loose",
            "[optional-dependencies]\n\"org.devlive.devforge.maven\" = \"*\"",
        ),
        true,
    );
    let check = world.check("maven");
    assert!(check.is_dynamic(), "{check:?}");
    assert_eq!(*check.cascade(), names(&["spring", "boot-tools"]));

    // A native dependent pins the whole chain.
    world.add(
        manifest(
            "engine",
            "runtime = \"native\"\nentry = \"engine\"",
            "[dependencies]\n\"org.devlive.devforge.spring\" = \"*\"",
        ),
        true,
    );
    let check = world.check("maven");
    assert_eq!(
        reasons(&check),
        [
            "plugin.dynamic.native-runtime {plugin=\"org.devlive.devforge.engine\", via=\"org.devlive.devforge.maven\"}"
        ]
    );
    assert_eq!(*check.cascade(), names(&["spring", "boot-tools", "engine"]));
}

#[test]
fn contributors_to_its_points_must_follow_too() {
    let world = World::new();
    world.add(
        wasm("maven", "[[extension-points]]\nname = \"importContributor\"\ndynamic = true\ndeclarative = true"),
        true,
    );
    world.add(
        wasm(
            "lombok",
            "[[extensions.\"org.devlive.devforge.maven.importContributor\"]]\nid = \"lombok\"",
        ),
        false,
    );
    let check = world.check("maven");
    assert!(check.is_dynamic(), "{check:?}");
    assert_eq!(*check.cascade(), names(&["lombok"]));

    world.add(
        manifest(
            "legacy",
            "runtime = \"wasm\"\nentry = \"plugin.wasm\"\ndynamic = false",
            "[[extensions.\"org.devlive.devforge.maven.importContributor\"]]\nid = \"legacy\"",
        ),
        false,
    );
    let check = world.check("maven");
    assert_eq!(
        reasons(&check),
        [
            "plugin.dynamic.opted-out {plugin=\"org.devlive.devforge.legacy\", via=\"org.devlive.devforge.maven\"}"
        ]
    );
}

#[test]
fn checks_a_new_version_before_it_is_registered() {
    let world = World::new();
    world.add(wasm("maven", ""), true);
    world.add(
        wasm(
            "spring",
            "[dependencies]\n\"org.devlive.devforge.maven\" = \"*\"",
        ),
        true,
    );
    let update = manifest("maven", "runtime = \"native\"\nentry = \"maven\"", "");
    let check = check_dynamic_manifest(&world.plugins, &world.extensions, &update);
    assert_eq!(
        reasons(&check),
        ["plugin.dynamic.native-runtime {plugin=\"org.devlive.devforge.maven\"}"]
    );
    assert_eq!(*check.cascade(), names(&["spring"]));

    assert_eq!(
        check_dynamic(&world.plugins, &world.extensions, &id("nope"))
            .expect_err("unknown")
            .code(),
        "plugin.not-found"
    );
}
