use std::collections::BTreeSet;
use std::path::PathBuf;

use devforge_base::Error;

use super::super::tests::{World, applied, depends_on, id, manifest, names};
use super::DisableImpact;
use crate::{ChangeOutcome, DisabledList, InstallReason, Origin, PluginState};

fn optional_on(name: &str) -> String {
    format!("[optional-dependencies]\n\"org.devlive.devforge.{name}\" = \"*\"")
}

/// maven ← spring ← boot, and lombok optionally on maven.
fn world() -> World {
    let world = World::new();
    world.install(manifest("maven", "1.0.0", "", ""));
    world.install(manifest("spring", "1.0.0", "", &depends_on("maven")));
    world.install(manifest("boot", "1.0.0", "", &depends_on("spring")));
    world.install(manifest("lombok", "1.0.0", "", &optional_on("maven")));
    for name in ["maven", "spring", "boot", "lombok"] {
        world.manager.activate(&id(name)).expect("activate");
    }
    world.runtime.take_log();
    world
}

#[test]
fn analyses_the_cascade_of_disabling() {
    let world = world();
    assert_eq!(
        world.manager.disable_impact(&id("maven")).expect("impact"),
        DisableImpact {
            required_by: names(&["spring", "boot"]),
            optional_for: names(&["lombok"]),
        }
    );
    assert_eq!(
        world.manager.disable_impact(&id("boot")).expect("impact"),
        DisableImpact::default()
    );
    let error = world
        .manager
        .disable_impact(&id("missing"))
        .expect_err("missing");
    assert_eq!(error.code(), "plugin.not-found");
}

#[test]
fn disabling_takes_dependents_along() {
    let world = world();
    let outcome = world.manager.disable(&id("maven")).expect("disable");
    let (cascade, failed) = applied(&outcome);
    assert!(failed.is_empty(), "{failed:?}");
    assert!(cascade.is_superset(&names(&["spring", "boot"])));
    for name in ["maven", "spring", "boot"] {
        assert_eq!(world.state(name), Some(PluginState::Disabled), "{name}");
    }
    assert_eq!(world.state("lombok"), Some(PluginState::Active));
    let log = world.runtime.take_log();
    let position = |line: &str| log.iter().position(|l| l == line).expect(line);
    assert!(position("deactivate boot@1.0.0") < position("deactivate spring@1.0.0"));
    assert!(position("deactivate spring@1.0.0") < position("deactivate maven@1.0.0"));

    // Disabling again changes nothing.
    let again = world.manager.disable(&id("maven")).expect("again");
    let (cascade, _) = applied(&again);
    assert!(cascade.is_empty());
}

#[test]
fn enabling_brings_back_what_it_requires() {
    let world = world();
    world.manager.disable(&id("maven")).expect("disable");
    assert_eq!(
        world
            .manager
            .enable_requirements(&id("boot"))
            .expect("needs"),
        names(&["maven", "spring"])
    );

    let outcome = world.manager.enable(&id("boot")).expect("enable");
    let (cascade, failed) = applied(&outcome);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(cascade, &names(&["maven", "spring"]));
    for name in ["maven", "spring", "boot"] {
        assert_eq!(world.state(name), Some(PluginState::Resolved), "{name}");
    }
    world.manager.activate(&id("boot")).expect("activate");
}

#[test]
fn the_choice_is_saved() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("disabled-plugins.txt");
    let mut world = world();
    world.manager = world
        .manager
        .with_disabled_list(DisabledList::load(path.clone()).expect("load"));

    world.manager.disable(&id("spring")).expect("disable");
    let saved = DisabledList::load(path.clone()).expect("load");
    assert_eq!(saved.disabled(), &names(&["spring", "boot"]));

    world
        .manager
        .quarantine(&id("lombok"), Error::new("wasm.trap"))
        .expect("quarantine");
    let saved = DisabledList::load(path.clone()).expect("load");
    assert_eq!(saved.quarantined(), &names(&["lombok"]));

    world.manager.enable(&id("spring")).expect("enable");
    world.manager.restore(&id("lombok")).expect("restore");
    let saved = DisabledList::load(path).expect("load");
    assert_eq!(saved.disabled(), &names(&["boot"]));
    assert_eq!(saved.quarantined(), &BTreeSet::new());
}

#[test]
fn a_plugin_that_cannot_stop_at_runtime_is_disabled_at_the_next_start() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("disabled-plugins.txt");
    let mut world = World::new();
    world.manager = world
        .manager
        .with_disabled_list(DisabledList::load(path.clone()).expect("load"));
    // Registered at startup: installing it at runtime would itself need a restart.
    world
        .manager
        .plugins()
        .register(
            manifest("fixed", "1.0.0", "dynamic = false", ""),
            PathBuf::from("/plugins"),
            Origin::User,
            BTreeSet::from([InstallReason::Explicit]),
            false,
        )
        .expect("register");
    world.manager.sync();
    world.manager.activate(&id("fixed")).expect("activate");

    let outcome = world.manager.disable(&id("fixed")).expect("disable");
    let ChangeOutcome::RestartRequired { reasons } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(reasons[0].code(), "plugin.dynamic.opted-out");
    assert_eq!(world.state("fixed"), Some(PluginState::Active));
    assert!(
        DisabledList::load(path)
            .expect("load")
            .is_disabled(&id("fixed"))
    );
}
