use std::sync::Arc;

use devforge_plugin_manifest::Edition;

use super::super::tests::{World, applied, depends_on, id, manifest, names};
use crate::entitlements::tests::Licensed;
use crate::{CommunityEntitlements, PluginState};

const STARTUP: &str = "[activation]\non = [\"onStartup\"]";

fn ultimate() -> Arc<Licensed> {
    Arc::new(Licensed::new(Edition::Ultimate, &["profiler.async"]))
}

#[test]
fn unentitled_plugins_and_their_dependents_do_not_resolve() {
    let world = World::new();
    world.install(manifest(
        "profiler",
        "1.0.0",
        "edition = \"ultimate\"",
        STARTUP,
    ));
    world.install(manifest("flame", "1.0.0", "", &depends_on("profiler")));
    assert_eq!(world.state("profiler"), Some(PluginState::ResolveFailed));
    assert_eq!(world.state("flame"), Some(PluginState::ResolveFailed));
    let record = world
        .manager
        .plugins()
        .get(&id("profiler"))
        .expect("record");
    assert_eq!(
        record.problem.map(|p| p.code().to_string()).as_deref(),
        Some("plugin.entitlement.missing")
    );
    assert!(world.manager.running_ids().is_empty());
}

#[test]
fn gaining_entitlements_loads_and_losing_them_unloads() {
    let world = World::new();
    world.install(manifest(
        "profiler",
        "1.0.0",
        "edition = \"ultimate\"",
        STARTUP,
    ));
    world.install(manifest(
        "async",
        "1.0.0",
        "entitlements = [\"profiler.async\"]",
        "",
    ));
    world.install(manifest(
        "flame",
        "1.0.0",
        "",
        &format!("{}\n{STARTUP}", depends_on("profiler")),
    ));
    world.install(manifest("core", "1.0.0", "", STARTUP));
    world.runtime.take_log();

    let outcome = world.manager.apply_entitlements(ultimate());
    let (cascade, failed) = applied(&outcome);
    assert!(cascade.is_empty() && failed.is_empty(), "{failed:?}");
    assert_eq!(world.state("profiler"), Some(PluginState::Active));
    assert_eq!(world.state("flame"), Some(PluginState::Active));
    assert_eq!(world.state("async"), Some(PluginState::Resolved));
    world.manager.activate(&id("async")).expect("activate");
    assert_eq!(
        world.manager.running_ids(),
        names(&["async", "core", "flame", "profiler"])
    );

    let outcome = world
        .manager
        .apply_entitlements(Arc::new(CommunityEntitlements));
    let (cascade, failed) = applied(&outcome);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(cascade, &names(&["async", "flame", "profiler"]));
    assert_eq!(world.manager.running_ids(), names(&["core"]));
    for name in ["async", "flame", "profiler"] {
        assert_eq!(
            world.state(name),
            Some(PluginState::ResolveFailed),
            "{name}"
        );
    }
    // Dependents stop before what they depend on.
    let log = world.runtime.take_log();
    let position = |line: &str| log.iter().position(|l| l == line).expect(line);
    assert!(position("deactivate flame@1.0.0") < position("deactivate profiler@1.0.0"));
}

#[test]
fn an_unchanged_license_changes_nothing() {
    let world = World::new();
    world.install(manifest("core", "1.0.0", "", STARTUP));
    let outcome = world
        .manager
        .apply_entitlements(Arc::new(CommunityEntitlements));
    let (cascade, failed) = applied(&outcome);
    assert!(cascade.is_empty() && failed.is_empty());
    assert_eq!(world.state("core"), Some(PluginState::Active));
}
