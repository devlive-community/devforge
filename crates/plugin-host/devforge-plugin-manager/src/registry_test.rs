use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use devforge_base::PluginId;
use devforge_ext::{MessageBus, Scope};
use devforge_plugin_manifest::Manifest;
use devforge_plugin_resolver::Environment;
use semver::Version;

use super::{InstallReason, Origin, PLUGIN_STATE_CHANGED, PluginRegistry};
use crate::{PluginEvent, PluginState};

fn manifest(name: &str, version: &str, deps: &str) -> Manifest {
    Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.{name}\"\nname = \"plugin.{name}.name\"\nversion = \"{version}\"\n[compatibility]\nplatform = \"^1.0\"\n[dependencies]\n{deps}"
    ))
    .expect("manifest")
}

fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

fn registry() -> (PluginRegistry, Arc<MessageBus>) {
    let bus = MessageBus::new("app");
    let environment = Environment {
        platform: Version::new(1, 2, 0),
        api: BTreeMap::new(),
    };
    (PluginRegistry::new(Arc::clone(&bus), environment), bus)
}

fn add(registry: &PluginRegistry, manifest: Manifest) {
    registry
        .register(
            manifest,
            PathBuf::from("/plugins"),
            Origin::User,
            BTreeSet::from([InstallReason::Explicit]),
            false,
        )
        .expect("register");
}

#[test]
fn resolves_plugins_against_each_other_and_announces_changes() {
    let (registry, bus) = registry();
    let scope = Scope::root("test");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    bus.subscribe(&PLUGIN_STATE_CHANGED, &scope, move |change| {
        sink.lock()
            .expect("lock")
            .push((change.id.clone(), change.to));
    })
    .expect("subscribe");

    add(&registry, manifest("jvm", "1.2.0", ""));
    add(
        &registry,
        manifest("maven", "1.0.0", "\"org.devlive.devforge.jvm\" = \"^1.0\""),
    );
    add(
        &registry,
        manifest("gradle", "1.0.0", "\"org.devlive.devforge.jvm\" = \"^2.0\""),
    );
    registry.resolve_all();

    assert_eq!(registry.state(&id("jvm")), Some(PluginState::Resolved));
    assert_eq!(registry.state(&id("maven")), Some(PluginState::Resolved));
    let gradle = registry.get(&id("gradle")).expect("gradle");
    assert_eq!(gradle.state, PluginState::ResolveFailed);
    assert!(gradle.problem.is_some());
    assert_eq!(registry.contributing().len(), 2);
    assert_eq!(seen.lock().expect("lock").len(), 3);

    // Disabling the dependency makes its dependents fail on the next pass.
    registry
        .transition(&id("jvm"), PluginEvent::Disable, None)
        .expect("disable");
    registry.resolve_all();
    assert_eq!(
        registry.state(&id("maven")),
        Some(PluginState::ResolveFailed)
    );
    registry
        .transition(&id("jvm"), PluginEvent::Enable, None)
        .expect("enable");
    registry.resolve_all();
    assert_eq!(registry.state(&id("maven")), Some(PluginState::Resolved));
}

#[test]
fn guards_registration_and_removal() {
    let (registry, _bus) = registry();
    add(&registry, manifest("jvm", "1.0.0", ""));
    let duplicate = registry.register(
        manifest("jvm", "1.0.1", ""),
        PathBuf::new(),
        Origin::User,
        BTreeSet::new(),
        false,
    );
    assert_eq!(
        duplicate.expect_err("dup").code(),
        "plugin.already-registered"
    );

    let broken = Manifest::parse(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.x\"\nname = \"plugin.x.name\"\nversion = \"1.0.0\"\nruntime = \"wasm\"\n",
    )
    .expect("parse");
    let refused = registry.register(broken, PathBuf::new(), Origin::User, BTreeSet::new(), false);
    assert_eq!(
        refused.expect_err("invalid").code(),
        "plugin.manifest.invalid"
    );

    registry.resolve_all();
    registry
        .transition(&id("jvm"), PluginEvent::Activate, None)
        .expect("activate");
    assert_eq!(
        registry.unregister(&id("jvm")).expect_err("active").code(),
        "plugin.still-active"
    );
    assert_eq!(
        registry
            .transition(&id("jvm"), PluginEvent::Disable, None)
            .expect_err("active")
            .code(),
        "plugin.state.invalid-transition"
    );
    registry
        .transition(&id("jvm"), PluginEvent::Unload, None)
        .expect("unload");
    registry.set_pinned(&id("jvm"), true).expect("pin");
    assert!(registry.unregister(&id("jvm")).expect("removed").pinned);
    assert!(registry.list().is_empty());
}
